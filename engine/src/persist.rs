//! Binary catalog snapshots for fast startup.
//!
//! Snapshots are written atomically (temp file + rename). A future Google Cloud
//! Storage / Firebase Storage backend can implement [`SnapshotStore`] without
//! changing catalog code.

use crate::catalog::Facets;
use crate::config::{
    ABS_GRAM, IVAL_CLAMP, IVAL_GRAM, MAX_GRAM_POSTINGS, MAX_THEMES, MIN_ACTIVE_GRAMS, MIN_IOI,
    MIN_LINE_NOTES, RHYTHM_CLAMP, THEME_GRAM, THEME_MERGE_OVERLAP, THEME_MIN_DISTINCT,
    THEME_MIN_NOTES,
};
use crate::index::NgramIndex;
use crate::ingest::{self, LoadStats};
use crate::model::{Format, KeyMode, KeySig, Line, LineKind, Note, Song, SongMeta, Theme, TimeSig};
use crate::Catalog;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

/// On-disk format version; bump when the snapshot layout changes.
pub const FORMAT_VERSION: u32 = 2;

const MAGIC: &[u8; 4] = b"MSIX";

/// Index-building parameters captured at snapshot creation; mismatch triggers rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildParams {
    pub ival_gram: usize,
    pub abs_gram: usize,
    pub ival_clamp: i32,
    pub rhythm_clamp: i32,
    pub min_ioi: f64,
    pub min_line_notes: usize,
    pub max_gram_postings: usize,
    pub min_active_grams: usize,
    pub theme_gram: usize,
    pub theme_min_notes: usize,
    pub theme_min_distinct: usize,
    pub theme_merge_overlap: f64,
    pub max_themes: usize,
}

impl BuildParams {
    pub fn current() -> Self {
        BuildParams {
            ival_gram: IVAL_GRAM,
            abs_gram: ABS_GRAM,
            ival_clamp: IVAL_CLAMP,
            rhythm_clamp: RHYTHM_CLAMP,
            min_ioi: MIN_IOI,
            min_line_notes: MIN_LINE_NOTES,
            max_gram_postings: MAX_GRAM_POSTINGS,
            min_active_grams: MIN_ACTIVE_GRAMS,
            theme_gram: THEME_GRAM,
            theme_min_notes: THEME_MIN_NOTES,
            theme_min_distinct: THEME_MIN_DISTINCT,
            theme_merge_overlap: THEME_MERGE_OVERLAP,
            max_themes: MAX_THEMES,
        }
    }
}

/// Lightweight corpus fingerprint for staleness detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusFingerprint {
    pub file_count: u64,
    pub total_bytes: u64,
    /// Unix seconds of the newest score file mtime.
    pub max_mtime_secs: u64,
}

/// Snapshot metadata stored alongside catalog payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotHeader {
    pub format_version: u32,
    pub engine_version: String,
    pub build_params: BuildParams,
    /// Canonical corpus root path used when the snapshot was built.
    pub corpus_root: String,
    pub fingerprint: CorpusFingerprint,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SnapshotPayload {
    header: SnapshotHeader,
    songs: Vec<SongData>,
    lines: Vec<LineData>,
    interval_idx: NgramIndexData,
    abs_idx: NgramIndexData,
    facets: FacetsData,
    note_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SongData {
    idx: u32,
    id: String,
    meta: SongMeta,
    format: Format,
    rel_path: String,
    key: Option<KeySig>,
    time_sig: Option<TimeSig>,
    tempo: Option<f32>,
    measure_count: u32,
    measure_labels: Vec<String>,
    lines: Vec<u32>,
    themes: Vec<ThemeData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ThemeData {
    id: u32,
    len: u32,
    occurrences: Vec<(u32, u32, u32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LineData {
    id: u32,
    song: u32,
    kind: LineKind,
    part: Option<String>,
    staff: Option<u8>,
    voice: Option<String>,
    track: Option<u16>,
    is_top: bool,
    notes: Vec<NoteData>,
    ivals: Vec<i8>,
    rhythm: Vec<i8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct NoteData {
    onset: f64,
    dur: f64,
    beat: f64,
    measure: u32,
    pitch: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct NgramIndexData {
    postings: Vec<(u32, u32)>,
    offset_entries: Vec<(u32, (u32, u32))>,
    gram: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FacetsData {
    genres: Vec<(String, usize)>,
    instruments: Vec<(String, usize)>,
    keys: Vec<((i8, Option<u8>), usize)>,
    time_signatures: Vec<((u32, u32), usize)>,
    tempo: Option<(f32, f32)>,
    composers: Vec<(String, usize)>,
}

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("snapshot file is too short or truncated")]
    Truncated,
    #[error("bad snapshot magic (not a musisearch index file)")]
    BadMagic,
    #[error("unsupported snapshot format version {0} (expected {FORMAT_VERSION})")]
    UnsupportedVersion(u32),
    #[error("snapshot decode error: {0}")]
    Decode(String),
    #[error("snapshot header mismatch: {0}")]
    HeaderMismatch(String),
    #[error("corpus fingerprint mismatch: snapshot {snap:?} vs corpus {live:?}")]
    FingerprintMismatch {
        snap: CorpusFingerprint,
        live: CorpusFingerprint,
    },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Backing store for catalog snapshots (local file today; GCS/Firebase later).
pub trait SnapshotStore {
    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, SnapshotError>;
    fn write_bytes(&self, path: &Path, data: &[u8]) -> Result<(), SnapshotError>;
}

/// Local filesystem snapshot store.
#[derive(Debug, Default, Clone, Copy)]
pub struct FileSnapshotStore;

impl SnapshotStore for FileSnapshotStore {
    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, SnapshotError> {
        std::fs::read(path).map_err(SnapshotError::from)
    }

    fn write_bytes(&self, path: &Path, data: &[u8]) -> Result<(), SnapshotError> {
        write_atomic(path, data)
    }
}

/// Options controlling catalog load vs rebuild.
#[derive(Debug, Clone, Default)]
pub struct CatalogLoadOptions {
    pub index_file: Option<PathBuf>,
    pub rebuild: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogLoadSource {
    Built,
    Snapshot,
}

/// Compute corpus fingerprint by walking score files (same filter as ingest).
pub fn corpus_fingerprint(dir: &Path) -> std::io::Result<CorpusFingerprint> {
    let mut paths: Vec<PathBuf> = Vec::new();
    ingest::collect_score_paths(dir, &mut paths)?;
    let mut file_count = 0u64;
    let mut total_bytes = 0u64;
    let mut max_mtime_secs = 0u64;
    for p in paths {
        let meta = std::fs::metadata(&p)?;
        file_count += 1;
        total_bytes += meta.len();
        if let Ok(mtime) = meta.modified()
            && let Ok(secs) = mtime.duration_since(UNIX_EPOCH)
        {
            max_mtime_secs = max_mtime_secs.max(secs.as_secs());
        }
    }
    Ok(CorpusFingerprint {
        file_count,
        total_bytes,
        max_mtime_secs,
    })
}

fn canonical_path(dir: &Path) -> String {
    std::fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn index_to_data(idx: &NgramIndex) -> NgramIndexData {
    let mut offset_entries: Vec<_> = idx.offsets.iter().map(|(&k, &v)| (k, v)).collect();
    offset_entries.sort_unstable_by_key(|(k, _)| *k);
    NgramIndexData {
        postings: idx
            .postings
            .iter()
            .map(|p| (p.line, p.pos))
            .collect(),
        offset_entries,
        gram: idx.gram,
    }
}

fn index_from_data(data: NgramIndexData) -> NgramIndex {
    use crate::model::Posting;
    let postings = data
        .postings
        .into_iter()
        .map(|(line, pos)| Posting { line, pos })
        .collect();
    let offsets: FxHashMap<u32, (u32, u32)> = data.offset_entries.into_iter().collect();
    NgramIndex {
        postings,
        offsets,
        gram: data.gram,
    }
}

fn facets_to_data(f: &Facets) -> FacetsData {
    FacetsData {
        genres: f.genres.clone(),
        instruments: f.instruments.clone(),
        keys: f
            .keys
            .iter()
            .map(|(k, c)| ((k.fifths, k.mode.map(|m| m as u8)), *c))
            .collect(),
        time_signatures: f
            .time_signatures
            .iter()
            .map(|(t, c)| ((t.beats, t.beat_type), *c))
            .collect(),
        tempo: f.tempo,
        composers: f.composers.clone(),
    }
}

fn facets_from_data(f: FacetsData) -> Facets {
    Facets {
        genres: f.genres,
        instruments: f.instruments,
        keys: f
            .keys
            .into_iter()
            .map(|((fifths, mode), c)| {
                let mode = mode.map(|m| {
                    if m == KeyMode::Major as u8 {
                        KeyMode::Major
                    } else {
                        KeyMode::Minor
                    }
                });
                (KeySig { fifths, mode }, c)
            })
            .collect(),
        time_signatures: f
            .time_signatures
            .into_iter()
            .map(|((beats, beat_type), c)| (TimeSig { beats, beat_type }, c))
            .collect(),
        tempo: f.tempo,
        composers: f.composers,
    }
}

fn catalog_to_payload(cat: &Catalog, corpus_dir: &Path) -> anyhow::Result<SnapshotPayload> {
    let corpus_root = canonical_path(corpus_dir);
    let fingerprint = corpus_fingerprint(corpus_dir)?;
    let header = SnapshotHeader {
        format_version: FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        build_params: BuildParams::current(),
        corpus_root,
        fingerprint,
    };
    let songs: Vec<SongData> = cat
        .songs
        .iter()
        .map(|s| {
            let rel_path = ingest::rel_path_display(
                s.path
                    .strip_prefix(corpus_dir)
                    .unwrap_or(s.path.as_path()),
            );
            SongData {
                idx: s.idx,
                id: s.id.clone(),
                meta: s.meta.clone(),
                format: s.format,
                rel_path,
                key: s.key,
                time_sig: s.time_sig,
                tempo: s.tempo,
                measure_count: s.measure_count,
                measure_labels: s.measure_labels.clone(),
                lines: s.lines.clone(),
                themes: s
                    .themes
                    .iter()
                    .map(|t| ThemeData {
                        id: t.id,
                        len: t.len,
                        occurrences: t.occurrences.clone(),
                    })
                    .collect(),
            }
        })
        .collect();
    let lines: Vec<LineData> = cat
        .lines
        .iter()
        .map(|l| LineData {
            id: l.id,
            song: l.song,
            kind: l.kind,
            part: l.part.clone(),
            staff: l.staff,
            voice: l.voice.clone(),
            track: l.track,
            is_top: l.is_top,
            notes: l
                .notes
                .iter()
                .map(|n| NoteData {
                    onset: n.onset,
                    dur: n.dur,
                    beat: n.beat,
                    measure: n.measure,
                    pitch: n.pitch,
                })
                .collect(),
            ivals: l.ivals.clone(),
            rhythm: l.rhythm.clone(),
        })
        .collect();
    Ok(SnapshotPayload {
        header,
        songs,
        lines,
        interval_idx: index_to_data(&cat.interval_idx),
        abs_idx: index_to_data(&cat.abs_idx),
        facets: facets_to_data(&cat.facets),
        note_count: cat.note_count,
    })
}

fn payload_to_catalog(payload: SnapshotPayload, corpus_dir: &Path, build_ms: u64) -> Catalog {
    let songs: Vec<Song> = payload
        .songs
        .into_iter()
        .map(|s| Song {
            idx: s.idx,
            id: s.id,
            meta: s.meta,
            format: s.format,
            path: corpus_dir.join(s.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR)),
            key: s.key,
            time_sig: s.time_sig,
            tempo: s.tempo,
            measure_count: s.measure_count,
            measure_labels: s.measure_labels,
            lines: s.lines,
            themes: s
                .themes
                .into_iter()
                .map(|t| Theme {
                    id: t.id,
                    len: t.len,
                    occurrences: t.occurrences,
                })
                .collect(),
        })
        .collect();
    let lines: Vec<Line> = payload
        .lines
        .into_iter()
        .map(|l| Line {
            id: l.id,
            song: l.song,
            kind: l.kind,
            part: l.part,
            staff: l.staff,
            voice: l.voice,
            track: l.track,
            is_top: l.is_top,
            notes: l
                .notes
                .into_iter()
                .map(|n| Note {
                    onset: n.onset,
                    dur: n.dur,
                    beat: n.beat,
                    measure: n.measure,
                    pitch: n.pitch,
                })
                .collect(),
            ivals: l.ivals,
            rhythm: l.rhythm,
        })
        .collect();
    let mut by_id = FxHashMap::default();
    for s in &songs {
        by_id.insert(s.id.clone(), s.idx);
    }
    let groups = crate::catalog::line_groups(&songs, &lines);
    Catalog {
        songs,
        lines,
        groups,
        interval_idx: index_from_data(payload.interval_idx),
        abs_idx: index_from_data(payload.abs_idx),
        facets: facets_from_data(payload.facets),
        by_id,
        note_count: payload.note_count,
        build_ms,
    }
}

fn encode_payload(payload: &SnapshotPayload) -> Result<Vec<u8>, SnapshotError> {
    let body = postcard::to_allocvec(payload)
        .map_err(|e| SnapshotError::Decode(format!("encode: {e}")))?;
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn decode_payload(bytes: &[u8]) -> Result<SnapshotPayload, SnapshotError> {
    if bytes.len() < MAGIC.len() + 4 {
        return Err(SnapshotError::Truncated);
    }
    if &bytes[..MAGIC.len()] != MAGIC {
        return Err(SnapshotError::BadMagic);
    }
    let ver = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if ver != FORMAT_VERSION {
        return Err(SnapshotError::UnsupportedVersion(ver));
    }
    postcard::from_bytes(&bytes[8..])
        .map_err(|e| SnapshotError::Decode(format!("decode: {e}")))
}

fn validate_header(header: &SnapshotHeader, corpus_dir: &Path) -> Result<(), SnapshotError> {
    if header.format_version != FORMAT_VERSION {
        return Err(SnapshotError::UnsupportedVersion(header.format_version));
    }
    if header.engine_version != env!("CARGO_PKG_VERSION") {
        return Err(SnapshotError::HeaderMismatch(format!(
            "engine version {} != {}",
            header.engine_version,
            env!("CARGO_PKG_VERSION")
        )));
    }
    if header.build_params != BuildParams::current() {
        return Err(SnapshotError::HeaderMismatch(
            "build parameters differ from current engine".into(),
        ));
    }
    if corpus_dir.exists() {
        let live = corpus_fingerprint(corpus_dir).map_err(SnapshotError::from)?;
        if live != header.fingerprint {
            return Err(SnapshotError::FingerprintMismatch {
                snap: header.fingerprint.clone(),
                live,
            });
        }
    }
    Ok(())
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), SnapshotError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("msidx.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Read and validate a snapshot from `path`, returning the catalog rooted at `corpus_dir`.
pub fn read_snapshot(path: &Path, corpus_dir: &Path) -> Result<Catalog, SnapshotError> {
    read_snapshot_with_store(&FileSnapshotStore, path, corpus_dir)
}

pub fn read_snapshot_with_store<S: SnapshotStore>(
    store: &S,
    path: &Path,
    corpus_dir: &Path,
) -> Result<Catalog, SnapshotError> {
    let t = Instant::now();
    let bytes = store.read_bytes(path)?;
    let payload = decode_payload(&bytes)?;
    validate_header(&payload.header, corpus_dir)?;
    let build_ms = t.elapsed().as_millis() as u64;
    Ok(payload_to_catalog(payload, corpus_dir, build_ms))
}

/// Serialize `cat` and write it atomically to `path`.
pub fn write_snapshot(path: &Path, cat: &Catalog, corpus_dir: &Path) -> anyhow::Result<()> {
    write_snapshot_with_store(&FileSnapshotStore, path, cat, corpus_dir)
}

pub fn write_snapshot_with_store<S: SnapshotStore>(
    store: &S,
    path: &Path,
    cat: &Catalog,
    corpus_dir: &Path,
) -> anyhow::Result<()> {
    let payload = catalog_to_payload(cat, corpus_dir)?;
    let bytes = encode_payload(&payload)?;
    store.write_bytes(path, &bytes)?;
    Ok(())
}

impl Catalog {
    /// Load from snapshot if valid, otherwise build from corpus and optionally save.
    pub fn load_or_build(dir: &Path, opts: &CatalogLoadOptions) -> anyhow::Result<(Self, CatalogLoadSource)> {
        let (cat, src, _) = Self::load_or_build_with_stats(dir, opts)?;
        Ok((cat, src))
    }

    /// Like [`load_or_build`] but also returns ingestion stats when built from corpus files.
    pub fn load_or_build_with_stats(
        dir: &Path,
        opts: &CatalogLoadOptions,
    ) -> anyhow::Result<(Self, CatalogLoadSource, LoadStats)> {
        if !opts.rebuild
            && let Some(ref path) = opts.index_file
        {
            match read_snapshot(path, dir) {
                Ok(cat) => {
                    tracing::info!(
                        path = %path.display(),
                        songs = cat.songs.len(),
                        load_ms = cat.build_ms,
                        "loaded catalog snapshot"
                    );
                    let stats = LoadStats {
                        total_files: cat.songs.len(),
                        loaded_files: cat.songs.len(),
                        failed_files: 0,
                        failure_reasons: FxHashMap::default(),
                    };
                    return Ok((cat, CatalogLoadSource::Snapshot, stats));
                }
                Err(e) => {
                    tracing::warn!(
                        path = %path.display(),
                        reason = %e,
                        "snapshot invalid or stale, rebuilding index"
                    );
                }
            }
        }
        let (cat, stats) = Self::build_with_stats(dir)?;
        if let Some(ref path) = opts.index_file {
            if let Err(e) = write_snapshot(path, &cat, dir) {
                tracing::warn!(path = %path.display(), reason = %e, "failed to write snapshot");
            } else {
                tracing::info!(path = %path.display(), "wrote catalog snapshot");
            }
        }
        Ok((cat, CatalogLoadSource::Built, stats))
    }

    /// Build catalog from corpus and write snapshot (no load attempt).
    pub fn build_and_save(dir: &Path, out: &Path) -> anyhow::Result<(Self, LoadStats)> {
        let (cat, stats) = Self::build_with_stats(dir)?;
        write_snapshot(out, &cat, dir)?;
        Ok((cat, stats))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::slugify;

    #[test]
    fn header_mismatch_rejected() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus");
        let cat = Catalog::build(&dir).unwrap();
        let mut payload = catalog_to_payload(&cat, &dir).unwrap();
        payload.header.build_params.ival_gram = 99;
        let bytes = encode_payload(&payload).unwrap();
        let snap = std::env::temp_dir().join("musisearch-header-unit.msidx");
        std::fs::write(&snap, &bytes).unwrap();
        match read_snapshot(&snap, &dir) {
            Err(e) => assert!(matches!(e, SnapshotError::HeaderMismatch(_)), "got {e}"),
            Ok(_) => panic!("bad build params should fail"),
        }
        let _ = std::fs::remove_file(&snap);
    }

    #[test]
    fn round_trip_header_fields() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus");
        let cat = Catalog::build(&dir).unwrap();
        let payload = catalog_to_payload(&cat, &dir).unwrap();
        assert_eq!(payload.header.format_version, FORMAT_VERSION);
        assert_eq!(payload.header.build_params, BuildParams::current());
        assert!(payload.header.fingerprint.file_count > 0);
        let bytes = encode_payload(&payload).unwrap();
        let decoded = decode_payload(&bytes).unwrap();
        assert_eq!(decoded.header, payload.header);
        let cat2 = payload_to_catalog(decoded, &dir, 0);
        assert_eq!(cat.songs.len(), cat2.songs.len());
        assert_eq!(cat.lines.len(), cat2.lines.len());
        assert_eq!(cat.note_count, cat2.note_count);
        assert_eq!(cat.interval_idx.len(), cat2.interval_idx.len());
        for s in &cat.songs {
            let s2 = cat2.song(&s.id).unwrap();
            assert_eq!(s.id, s2.id);
            assert!(s2.path.exists() || !slugify(&s.id).is_empty());
        }
    }
}