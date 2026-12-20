//! Serde DTOs for the frozen HTTP API (DESIGN §4). All JSON is camelCase.

use crate::catalog::Catalog;
use crate::model::{Format, KeySig, Line, LineKind, Note, Song, Span, TimeSig};
use crate::search::{Hit, SearchOutput};
use serde::Serialize;

pub use crate::search::{Filters, Mode, QueryNote, SearchRequest};

#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub error: ErrorInfo,
}

#[derive(Debug, Serialize)]
pub struct ErrorInfo {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub status: &'static str,
    pub version: &'static str,
    pub song_count: usize,
    pub line_count: usize,
    pub note_count: usize,
    pub build_ms: u64,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SpanDto {
    pub start_measure: u32,
    pub end_measure: u32,
    pub start_beat: f64,
    pub end_beat: f64,
    pub start_measure_label: String,
    pub end_measure_label: String,
}

impl From<Span> for SpanDto {
    fn from(s: Span) -> Self {
        SpanDto {
            start_measure: s.start_measure,
            end_measure: s.end_measure,
            start_beat: round(s.start_beat, 4),
            end_beat: round(s.end_beat, 4),
            start_measure_label: s.start_measure_label,
            end_measure_label: s.end_measure_label,
        }
    }
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SongSummary {
    pub id: String,
    pub title: String,
    pub composer: Option<String>,
    pub genres: Vec<String>,
    pub instruments: Vec<String>,
    pub format: Format,
    pub file_name: String,
    pub file_url: String,
    pub key: Option<KeySig>,
    pub key_name: Option<String>,
    pub time_signature: Option<TimeSig>,
    pub tempo_bpm: Option<f64>,
    pub measure_count: u32,
    pub line_count: usize,
    pub theme_count: usize,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LineInfo {
    pub line_id: u32,
    pub kind: LineKind,
    pub part: Option<String>,
    pub staff: Option<u8>,
    pub voice: Option<String>,
    pub track: Option<u16>,
    pub is_top: bool,
    pub note_count: usize,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NoteOut {
    pub midi: u8,
    pub onset: f64,
    pub duration: f64,
    pub measure: u32,
    pub beat: f64,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ThemeOccurrence {
    #[serde(flatten)]
    pub span: SpanDto,
    pub line_id: u32,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDto {
    pub theme_id: u32,
    pub note_count: u32,
    pub occurrences: Vec<ThemeOccurrence>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongDetail {
    #[serde(flatten)]
    pub summary: SongSummary,
    pub lines: Vec<LineInfo>,
    pub themes: Vec<ThemeDto>,
}

#[derive(Debug, Serialize)]
pub struct SongList {
    pub songs: Vec<SongSummary>,
    pub total: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineNotes {
    pub line_id: u32,
    pub notes: Vec<NoteOut>,
}

#[derive(Debug, Serialize)]
pub struct NameCount {
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct KeyFacet {
    pub key: KeySig,
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeSigFacet {
    pub time_signature: TimeSig,
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct TempoRange {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FacetsDto {
    pub genres: Vec<NameCount>,
    pub instruments: Vec<NameCount>,
    pub keys: Vec<KeyFacet>,
    pub time_signatures: Vec<TimeSigFacet>,
    pub tempo: Option<TempoRange>,
    pub composers: Vec<NameCount>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchedNote {
    #[serde(flatten)]
    pub note: NoteOut,
    pub query_index: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreBreakdown {
    pub pitch: f64,
    pub rhythm: f64,
    pub theme: f64,
    pub top_line: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub rank: usize,
    pub song: SongSummary,
    pub line: LineInfo,
    pub span: SpanDto,
    pub score: f64,
    pub score_breakdown: ScoreBreakdown,
    pub transposition: i32,
    pub theme_id: Option<u32>,
    pub matched_notes: Vec<MatchedNote>,
    /// Matches in this song including this one (1 + repeats).
    pub match_count: usize,
    /// The other matches in this song, best first.
    pub repeats: Vec<RepeatDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatDto {
    pub line_id: u32,
    pub span: SpanDto,
    pub score: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub query_note_count: usize,
    pub mode: Mode,
    pub took_ms: f64,
    pub candidates_considered: usize,
}

pub fn round(x: f64, dp: i32) -> f64 {
    let f = 10f64.powi(dp);
    (x * f).round() / f
}

pub fn song_summary(s: &Song) -> SongSummary {
    SongSummary {
        id: s.id.clone(),
        title: s.meta.title.clone(),
        composer: s.meta.composer.clone(),
        genres: s.meta.genres.clone(),
        instruments: s.meta.instruments.clone(),
        format: s.format,
        file_name: s.file_name(),
        file_url: format!("/api/songs/{}/file", s.id),
        key: s.key,
        key_name: s.key.and_then(|k| k.name()),
        time_signature: s.time_sig,
        tempo_bpm: s.tempo.map(|t| round(t as f64, 2)),
        measure_count: s.measure_count,
        line_count: s.lines.len(),
        theme_count: s.themes.len(),
    }
}

pub fn line_info(l: &Line) -> LineInfo {
    LineInfo {
        line_id: l.id,
        kind: l.kind,
        part: l.part.clone(),
        staff: l.staff,
        voice: l.voice.clone(),
        track: l.track,
        is_top: l.is_top,
        note_count: l.notes.len(),
    }
}

pub fn note_out(n: &Note) -> NoteOut {
    NoteOut {
        midi: n.pitch,
        onset: round(n.onset, 4),
        duration: round(n.dur, 4),
        measure: n.measure,
        beat: round(n.beat, 4),
    }
}

pub fn song_detail(cat: &Catalog, s: &Song) -> SongDetail {
    SongDetail {
        summary: song_summary(s),
        lines: cat.song_lines(s).map(line_info).collect(),
        themes: s
            .themes
            .iter()
            .map(|t| ThemeDto {
                theme_id: t.id,
                note_count: t.len,
                occurrences: t
                    .occurrences
                    .iter()
                    .filter_map(|&(lid, st, en)| {
                        let l = cat.line(lid)?;
                        let (a, b) = (l.notes.get(st as usize)?, l.notes.get(en as usize)?);
                        Some(ThemeOccurrence {
                            span: Span::from_notes(s, a, b).into(),
                            line_id: lid,
                        })
                    })
                    .collect(),
            })
            .collect(),
    }
}

pub fn facets(cat: &Catalog) -> FacetsDto {
    let f = &cat.facets;
    FacetsDto {
        genres: f
            .genres
            .iter()
            .map(|(n, c)| NameCount {
                name: n.clone(),
                count: *c,
            })
            .collect(),
        instruments: f
            .instruments
            .iter()
            .map(|(n, c)| NameCount {
                name: n.clone(),
                count: *c,
            })
            .collect(),
        keys: f
            .keys
            .iter()
            .map(|(k, c)| KeyFacet {
                key: *k,
                name: k.name().unwrap_or_else(|| format!("{} fifths", k.fifths)),
                count: *c,
            })
            .collect(),
        time_signatures: f
            .time_signatures
            .iter()
            .map(|(t, c)| TimeSigFacet {
                time_signature: *t,
                count: *c,
            })
            .collect(),
        tempo: f.tempo.map(|(a, b)| TempoRange {
            min: round(a as f64, 2),
            max: round(b as f64, 2),
        }),
        composers: f
            .composers
            .iter()
            .map(|(n, c)| NameCount {
                name: n.clone(),
                count: *c,
            })
            .collect(),
    }
}

pub fn search_result(cat: &Catalog, out: &SearchOutput, rank: usize, h: &Hit) -> SearchResult {
    let song = &cat.songs[h.song as usize];
    let line = &cat.lines[h.line as usize];
    let qmap: rustc_hash::FxHashMap<usize, usize> = h
        .aligned
        .iter()
        .map(|&(qn, sn)| (sn, out.query.orig_index[qn]))
        .collect();
    SearchResult {
        rank,
        song: song_summary(song),
        line: line_info(line),
        span: Span::from_notes(song, &line.notes[h.start], &line.notes[h.end]).into(),
        score: round(h.score, 4),
        score_breakdown: ScoreBreakdown {
            pitch: round(h.pitch, 4),
            rhythm: round(h.rhythm, 4),
            theme: round(h.theme, 4),
            top_line: h.top,
        },
        transposition: h.transposition,
        theme_id: h.theme_id,
        matched_notes: (h.start..=h.end)
            .map(|i| MatchedNote {
                note: note_out(&line.notes[i]),
                query_index: qmap.get(&i).copied(),
            })
            .collect(),
        match_count: 1 + h.repeats.len(),
        repeats: h
            .repeats
            .iter()
            .map(|r| {
                let rl = &cat.lines[r.line as usize];
                RepeatDto {
                    line_id: r.line,
                    span: Span::from_notes(song, &rl.notes[r.start], &rl.notes[r.end]).into(),
                    score: round(r.score, 4),
                }
            })
            .collect(),
    }
}

pub fn search_response(cat: &Catalog, out: &SearchOutput) -> SearchResponse {
    SearchResponse {
        results: out
            .hits
            .iter()
            .enumerate()
            .map(|(i, h)| search_result(cat, out, i + 1, h))
            .collect(),
        query_note_count: out.query.pitches.len(),
        mode: out.mode,
        took_ms: round(out.took_ms, 3),
        candidates_considered: out.candidates_considered,
    }
}
