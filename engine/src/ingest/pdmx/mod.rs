//! PDMX dataset importer (`PDMX.csv` + extracted `.mxl` tree -> corpus dir + `.meta.json`).
//!
//! - [`piano_filter`]: the solo-piano filter (track list, part names, title and tags).
//! - [`dedup`]: one arrangement per song (melody fingerprints + titles).

mod dedup;
mod piano_filter;

use super::lines::split_lines;
use super::musicxml::parse_musicxml_with_parts;
use super::mxl::read_mxl;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use dedup::{Accepted, dedup_songs, melody_fingerprint, title_key, write_dedup_report};
use piano_filter::*;

#[derive(Debug, Clone)]
pub struct PdmxImportOptions {
    pub csv: PathBuf,
    pub mxl_root: PathBuf,
    pub out: PathBuf,
    pub limit: Option<usize>,
    /// Allow non-piano keyboard instruments (harpsichord, organ, celesta, clavichord, clavinet).
    pub allow_keyboard: bool,
    /// Keep every instrumentation, not only solo piano.
    pub all_instruments: bool,
    /// Drop other arrangements of the same song (melody fingerprint + title), keeping the most
    /// popular one.
    pub content_dedup: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdmxImportStats {
    pub rows_seen: usize,
    pub rows_kept: usize,
    pub dropped_license_conflict: usize,
    pub dropped_duplicate: usize,
    pub dropped_same_song: usize,
    pub dropped_too_many_parts: usize,
    pub dropped_non_piano_program: usize,
    pub dropped_non_piano_instrument_name: usize,
    pub dropped_non_piano_title_keyword: usize,
    pub dropped_missing_mxl_path: usize,
    pub dropped_missing_mxl_file: usize,
    pub dropped_parse_failure: usize,
    pub dropped_no_usable_lines: usize,
    pub dropped_copy_error: usize,
    pub hard_linked: usize,
    pub copied: usize,
    pub hit_limit: bool,
}

impl PdmxImportStats {
    pub fn total_dropped(&self) -> usize {
        self.dropped_license_conflict
            + self.dropped_duplicate
            + self.dropped_same_song
            + self.dropped_too_many_parts
            + self.dropped_non_piano_program
            + self.dropped_non_piano_instrument_name
            + self.dropped_non_piano_title_keyword
            + self.dropped_missing_mxl_path
            + self.dropped_missing_mxl_file
            + self.dropped_parse_failure
            + self.dropped_no_usable_lines
            + self.dropped_copy_error
    }

    pub fn print_summary(&self) {
        println!(
            "PDMX import summary{}:",
            if self.hit_limit {
                " (stopped at --limit)"
            } else {
                ""
            }
        );
        println!("  rows seen:                        {:>7}", self.rows_seen);
        println!("  rows kept:                        {:>7}", self.rows_kept);
        println!(
            "    hard-linked:                    {:>7}",
            self.hard_linked
        );
        println!("    copied:                         {:>7}", self.copied);
        println!(
            "  rows dropped:                     {:>7}",
            self.total_dropped()
        );
        println!(
            "    license conflict:               {:>7}",
            self.dropped_license_conflict
        );
        println!(
            "    duplicate:                      {:>7}",
            self.dropped_duplicate
        );
        println!(
            "    same song, other arrangement:   {:>7}",
            self.dropped_same_song
        );
        println!(
            "    too many parts/staves:          {:>7}",
            self.dropped_too_many_parts
        );
        println!(
            "    non-piano by program:           {:>7}",
            self.dropped_non_piano_program
        );
        println!(
            "    non-piano by instrument name:   {:>7}",
            self.dropped_non_piano_instrument_name
        );
        println!(
            "    non-piano by title keyword:     {:>7}",
            self.dropped_non_piano_title_keyword
        );
        println!(
            "    missing mxl path:               {:>7}",
            self.dropped_missing_mxl_path
        );
        println!(
            "    missing mxl file:               {:>7}",
            self.dropped_missing_mxl_file
        );
        println!(
            "    parse failure:                  {:>7}",
            self.dropped_parse_failure
        );
        println!(
            "    no usable lines:                {:>7}",
            self.dropped_no_usable_lines
        );
        println!(
            "    copy/link error:                {:>7}",
            self.dropped_copy_error
        );
    }
}

#[derive(Debug, Serialize)]
struct SidecarMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    composer: Option<String>,
    genres: Vec<String>,
}

/// Minimal RFC 4180 CSV record reader over a `BufRead`.
/// Handles UTF-8 BOM (stripped by caller), quoted fields, escaped `""`, `\r\n`/`\n`,
/// and embedded newlines inside quoted fields.
fn read_csv_record<R: BufRead>(
    reader: &mut R,
    buf: &mut String,
) -> std::io::Result<Option<Vec<String>>> {
    let mut record = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut started = false;

    loop {
        buf.clear();
        let n = reader.read_line(buf)?;
        if n == 0 {
            if !started && !in_quotes {
                return Ok(None);
            }
            record.push(field);
            return Ok(Some(record));
        }
        started = true;
        let line = buf.as_str();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if in_quotes {
                if c == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    field.push(c);
                }
            } else {
                match c {
                    ',' => {
                        record.push(std::mem::take(&mut field));
                    }
                    '"' if field.is_empty() => {
                        in_quotes = true;
                    }
                    '\r' | '\n' => {}
                    _ => {
                        field.push(c);
                    }
                }
            }
        }
        if !in_quotes {
            if record.is_empty()
                && field.is_empty()
                && line.trim_end_matches(['\r', '\n']).is_empty()
            {
                started = false;
                continue;
            }
            record.push(field);
            return Ok(Some(record));
        }
    }
}

fn is_true(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes"
    )
}

fn non_na(val: &str) -> Option<String> {
    let t = val.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") {
        None
    } else {
        Some(t.to_string())
    }
}

/// Parse dash/comma/semicolon-separated genres into lowercase deduplicated strings.
pub fn parse_genres(raw: &str) -> Vec<String> {
    let Some(val) = non_na(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tok in val.split(['-', ',', ';']) {
        let g = tok.trim().to_ascii_lowercase();
        if !g.is_empty() && g != "na" && !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

/// Normalize a PDMX `mxl` CSV path like `./mxl/1/11/Qm....mxl` into a relative path
/// under the `mxl/` root (e.g. `1/11/Qm....mxl`).
fn normalize_mxl_rel(raw: &str) -> Option<PathBuf> {
    let s = raw.trim().replace('\\', "/");
    let s = s.strip_prefix("./").unwrap_or(&s);
    let s = s.strip_prefix("mxl/").unwrap_or(s);
    let s = s.trim_start_matches('/');
    if s.is_empty() || s.eq_ignore_ascii_case("na") {
        return None;
    }
    // Guard against path traversal in untrusted CSV input.
    let mut rel = PathBuf::new();
    for comp in Path::new(s).components() {
        match comp {
            std::path::Component::Normal(c) => rel.push(c),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    (!rel.as_os_str().is_empty()).then_some(rel)
}

fn resolve_mxl_source(mxl_root: &Path, rel: &Path) -> Option<PathBuf> {
    let direct = mxl_root.join(rel);
    if direct.is_file() {
        return Some(direct);
    }
    let nested = mxl_root.join("mxl").join(rel);
    if nested.is_file() {
        return Some(nested);
    }
    None
}

fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<bool> {
    if let Ok(meta) = fs::metadata(dst)
        && let Ok(src_meta) = fs::metadata(src)
        && meta.len() == src_meta.len()
    {
        return Ok(true);
    }
    let _ = fs::remove_file(dst);
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(true),
        Err(_) => {
            fs::copy(src, dst)?;
            Ok(false)
        }
    }
}

struct Candidate {
    rel: PathBuf,
    src: PathBuf,
    title: Option<String>,
    composer: Option<String>,
    genres: Vec<String>,
    n_notes: usize,
    n_lyrics: usize,
    /// Normalized title words (score title and PDMX song name) for duplicate detection.
    title_keys: Vec<Vec<String>>,
    /// (favorites, views): the most popular arrangement of a song is the one kept.
    popularity: (u64, u64),
}

fn validate_candidate(
    cand: &Candidate,
    opts: &PdmxImportOptions,
) -> Result<Vec<u32>, FilterDropReason> {
    let bytes = fs::read(&cand.src).map_err(|_| FilterDropReason::ParseFailure)?;
    let xml = read_mxl(&bytes).map_err(|_| FilterDropReason::ParseFailure)?;
    let (score, meta) =
        parse_musicxml_with_parts(&xml).map_err(|_| FilterDropReason::ParseFailure)?;
    if !opts.all_instruments {
        classify_musicxml_score(&meta, opts.allow_keyboard)?;
        // Reject 1-staff scores where >=50% of notes carry lyrics (vocal melody / lead sheet lines).
        if meta.parts.len() == 1
            && meta.parts[0].staves.max(1) == 1
            && cand.n_lyrics >= 4
            && cand.n_lyrics.saturating_mul(2) >= cand.n_notes.max(1)
        {
            return Err(FilterDropReason::NonPianoInstrumentName);
        }
    }
    let lines = split_lines(&score);
    if lines.is_empty() {
        return Err(FilterDropReason::NoUsableLines);
    }
    Ok(melody_fingerprint(&lines))
}

fn record_drop(stats: &mut PdmxImportStats, reason: FilterDropReason) {
    match reason {
        FilterDropReason::TooManyParts => stats.dropped_too_many_parts += 1,
        FilterDropReason::NonPianoProgram => stats.dropped_non_piano_program += 1,
        FilterDropReason::NonPianoInstrumentName => stats.dropped_non_piano_instrument_name += 1,
        FilterDropReason::NonPianoTitleKeyword => stats.dropped_non_piano_title_keyword += 1,
        FilterDropReason::ParseFailure => stats.dropped_parse_failure += 1,
        FilterDropReason::NoUsableLines => stats.dropped_no_usable_lines += 1,
    }
}

/// Filter `PDMX.csv` and materialize the selected `.mxl` files and `.meta.json` sidecars.
///
/// Keeps license-safe rows from PDMX's deduplicated subset, then (unless `all_instruments`)
/// only solo piano, then removes remaining arrangements of the same song (see [`dedup_songs`]).
pub fn import_pdmx(opts: &PdmxImportOptions) -> anyhow::Result<PdmxImportStats> {
    let file = File::open(&opts.csv)
        .map_err(|e| anyhow::anyhow!("cannot open CSV {}: {e}", opts.csv.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut line_buf = String::with_capacity(4096);

    let Some(mut header) = read_csv_record(&mut reader, &mut line_buf)? else {
        anyhow::bail!("CSV {} is empty", opts.csv.display());
    };
    if let Some(first) = header.first_mut()
        && let Some(stripped) = first.strip_prefix('\u{FEFF}')
    {
        *first = stripped.to_string();
    }
    let cols: HashMap<String, usize> = header
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name.trim().to_string(), i))
        .collect();

    let need = |name: &str| -> anyhow::Result<usize> {
        cols.get(name)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing required CSV column '{name}'"))
    };
    let i_mxl = need("mxl")?;
    let i_no_lic = need("subset:no_license_conflict")?;
    let i_dedup = need("subset:deduplicated")?;
    let i_n_tracks = need("n_tracks")?;
    let i_tracks = need("tracks")?;
    let i_title = cols.get("title").copied();
    let i_subtitle = cols.get("subtitle").copied();
    let i_song_name = cols.get("song_name").copied();
    let i_composer = cols.get("composer_name").copied();
    let i_artist = cols.get("artist_name").copied();
    let i_genres = cols.get("genres").copied();
    let i_tags = cols.get("tags").copied();
    let i_n_notes = cols.get("n_notes").copied();
    let i_n_lyrics = cols.get("n_lyrics").copied();
    let i_favorites = cols.get("n_favorites").copied();
    let i_views = cols.get("n_views").copied();

    fn get(row: &[String], idx: Option<usize>) -> &str {
        idx.and_then(|i| row.get(i))
            .map(String::as_str)
            .unwrap_or("")
    }
    fn count(row: &[String], idx: Option<usize>) -> u64 {
        let s = get(row, idx).trim();
        s.parse::<u64>()
            .ok()
            .or_else(|| s.parse::<f64>().ok().map(|f| f.max(0.0) as u64))
            .unwrap_or(0)
    }

    fs::create_dir_all(&opts.out)?;
    let mut stats = PdmxImportStats::default();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut accepted: Vec<Accepted> = Vec::new();
    let batch_size = 1024usize;
    let mut eof = false;

    while !eof {
        if let Some(limit) = opts.limit
            && accepted.len() >= limit
        {
            stats.hit_limit = true;
            break;
        }

        // Fill a batch of CSV-eligible candidates while counting CSV-level drops in order.
        candidates.clear();
        while candidates.len() < batch_size {
            let Some(row) = read_csv_record(&mut reader, &mut line_buf)? else {
                eof = true;
                break;
            };
            stats.rows_seen += 1;

            if !is_true(get(&row, Some(i_no_lic))) {
                stats.dropped_license_conflict += 1;
                continue;
            }
            if !is_true(get(&row, Some(i_dedup))) {
                stats.dropped_duplicate += 1;
                continue;
            }
            let title_text = [
                non_na(get(&row, i_title)),
                non_na(get(&row, i_subtitle)),
                non_na(get(&row, i_song_name)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            if !opts.all_instruments {
                let n_tracks = get(&row, Some(i_n_tracks)).trim().parse::<u32>().ok();
                if !matches!(n_tracks, Some(1 | 2)) {
                    stats.dropped_too_many_parts += 1;
                    continue;
                }
                if let Err(reason) =
                    classify_csv_tracks(get(&row, Some(i_tracks)), opts.allow_keyboard)
                {
                    record_drop(&mut stats, reason);
                    continue;
                }
                if !title_text.is_empty()
                    && let Err(reason) = check_title_keywords(&title_text, opts.allow_keyboard)
                {
                    record_drop(&mut stats, reason);
                    continue;
                }
                if let Err(reason) = check_tags_keywords(get(&row, i_tags), &title_text) {
                    record_drop(&mut stats, reason);
                    continue;
                }
            }
            let Some(rel) = normalize_mxl_rel(get(&row, Some(i_mxl))) else {
                stats.dropped_missing_mxl_path += 1;
                continue;
            };
            let Some(src) = resolve_mxl_source(&opts.mxl_root, &rel) else {
                stats.dropped_missing_mxl_file += 1;
                continue;
            };

            let title = non_na(get(&row, i_title)).or_else(|| non_na(get(&row, i_song_name)));
            let composer = non_na(get(&row, i_composer)).or_else(|| non_na(get(&row, i_artist)));
            let genres = parse_genres(get(&row, i_genres));
            let n_notes = get(&row, i_n_notes).trim().parse::<usize>().unwrap_or(0);
            let n_lyrics = get(&row, i_n_lyrics).trim().parse::<usize>().unwrap_or(0);
            let title_keys = [non_na(get(&row, i_title)), non_na(get(&row, i_song_name))]
                .into_iter()
                .flatten()
                .map(|t| title_key(&t))
                .filter(|k| !k.is_empty())
                .collect();
            candidates.push(Candidate {
                rel,
                src,
                title,
                composer,
                genres,
                n_notes,
                n_lyrics,
                title_keys,
                popularity: (count(&row, i_favorites), count(&row, i_views)),
            });
        }

        if candidates.is_empty() {
            continue;
        }

        // Parse and validate the .mxl files in parallel.
        let verdicts: Vec<Result<Vec<u32>, FilterDropReason>> = candidates
            .par_iter()
            .map(|c| validate_candidate(c, opts))
            .collect();

        for (cand, verdict) in candidates.drain(..).zip(verdicts) {
            if let Some(limit) = opts.limit
                && accepted.len() >= limit
            {
                stats.hit_limit = true;
                break;
            }
            match verdict {
                Ok(grams) => accepted.push(Accepted { cand, grams }),
                Err(reason) => record_drop(&mut stats, reason),
            }
        }
    }

    // One arrangement per song.
    let keep = if opts.content_dedup {
        let (keep, pairs) = dedup_songs(&accepted);
        stats.dropped_same_song = pairs.len();
        write_dedup_report(&opts.out, &accepted, &pairs)?;
        keep
    } else {
        vec![true; accepted.len()]
    };

    for (a, keep) in accepted.into_iter().zip(keep) {
        if !keep {
            continue;
        }
        let cand = a.cand;
        let dst = opts.out.join(&cand.rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        match link_or_copy(&cand.src, &dst) {
            Ok(true) => stats.hard_linked += 1,
            Ok(false) => stats.copied += 1,
            Err(e) => {
                tracing::warn!(
                    "failed to link/copy {} -> {}: {e}",
                    cand.src.display(),
                    dst.display()
                );
                stats.dropped_copy_error += 1;
                continue;
            }
        }

        let meta = SidecarMeta {
            title: cand.title,
            composer: cand.composer,
            genres: cand.genres,
        };
        let stem = dst
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sidecar = dst.with_file_name(format!("{stem}.meta.json"));
        let mut w = BufWriter::new(File::create(&sidecar)?);
        serde_json::to_writer(&mut w, &meta)?;
        w.flush()?;

        stats.rows_kept += 1;
    }

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_mxl_bytes(xml: &str) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("META-INF/container.xml", opts).unwrap();
        w.write_all(
            br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="score.xml"/></rootfiles></container>"#,
        )
        .unwrap();
        w.start_file("score.xml", opts).unwrap();
        w.write_all(xml.as_bytes()).unwrap();
        w.finish().unwrap().into_inner()
    }

    fn make_musicxml(part_list: &str, parts: &str, title: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
    <score-partwise version="3.1">
      <work><work-title>{title}</work-title></work>
      <part-list>{part_list}</part-list>
      {parts}
    </score-partwise>"#
        )
    }

    fn four_notes(staves: u8) -> String {
        let staves_xml = if staves > 1 {
            format!("<staves>{staves}</staves>")
        } else {
            String::new()
        };
        format!(
            r#"<measure number="1">
      <attributes><divisions>1</divisions>{staves_xml}</attributes>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
      <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
      <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
    </measure>"#
        )
    }

    #[test]
    fn genres_are_lowercased_and_deduplicated() {
        assert_eq!(
            parse_genres("Classical-Soundtrack-classical"),
            vec!["classical", "soundtrack"]
        );
        assert_eq!(parse_genres("NA"), Vec::<String>::new());
    }

    #[test]
    fn csv_handles_quotes_escapes_and_newlines() {
        let data = "a,b,c\r\n1,\"hello, \"\"world\"\"\",\"line1\nline2\"\r\n3,NA,4\n";
        let mut r = BufReader::new(Cursor::new(data.as_bytes()));
        let mut buf = String::new();
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["1", "hello, \"world\"", "line1\nline2"]
        );
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["3", "NA", "4"]
        );
        assert!(read_csv_record(&mut r, &mut buf).unwrap().is_none());
    }

    #[test]
    fn normalizes_and_rejects_traversal_paths() {
        assert_eq!(
            normalize_mxl_rel("./mxl/1/11/abc.mxl"),
            Some(PathBuf::from("1").join("11").join("abc.mxl"))
        );
        assert_eq!(normalize_mxl_rel("../etc/passwd"), None);
        assert_eq!(normalize_mxl_rel("NA"), None);
    }

    #[test]
    fn end_to_end_import_filters_and_writes_sidecars() {
        let tmp = std::env::temp_dir().join(format!("musisearch-pdmx-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let mxl_root = tmp.join("mxl");
        let sub = mxl_root.join("1").join("11");
        fs::create_dir_all(&sub).unwrap();

        let piano_grand = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Grand Piano</part-name><score-instrument id="P1-I1"><instrument-name>Piano</instrument-name></score-instrument><midi-instrument id="P1-I1"><midi-program>1</midi-program></midi-instrument></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(2)),
            "Prelude",
        ));
        let piano_simple = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(1)),
            "Waltz",
        ));
        let flute_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(1)),
            "Grade 7 Flute",
        ));
        let guitar_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Classical Guitar</part-name></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(1)),
            "Etude",
        ));
        let empty_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
            r#"<part id="P1"><measure number="1"><attributes><divisions>1</divisions><staves>2</staves></attributes><note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note></measure></part>"#,
            "Too Short",
        ));
        let harpsichord_mxl = make_mxl_bytes(&make_musicxml(
            r#"<score-part id="P1"><part-name>Harpsichord</part-name><midi-instrument id="P1-I1"><midi-program>7</midi-program></midi-instrument></score-part>"#,
            &format!(r#"<part id="P1">{}</part>"#, four_notes(2)),
            "Partita",
        ));

        fs::write(sub.join("ok1.mxl"), &piano_grand).unwrap();
        fs::write(sub.join("ok2.mxl"), &piano_simple).unwrap();
        fs::write(sub.join("flute.mxl"), &flute_mxl).unwrap();
        fs::write(sub.join("guitar.mxl"), &guitar_mxl).unwrap();
        fs::write(sub.join("empty.mxl"), &empty_mxl).unwrap();
        fs::write(sub.join("bad.mxl"), b"not a zip file").unwrap();
        fs::write(sub.join("hb.mxl"), &harpsichord_mxl).unwrap();

        let csv_path = tmp.join("PDMX.csv");
        let csv = concat!(
            "mxl,subset:no_license_conflict,subset:deduplicated,n_tracks,tracks,title,subtitle,song_name,composer_name,artist_name,genres\n",
            "./mxl/1/11/ok1.mxl,True,True,1,0,\"Prelude, No. 1\",,,J.S. Bach,,Classical-Baroque\n",
            "./mxl/1/11/ok2.mxl,True,True,1,0,NA,,Waltz,NA,Chopin,NA\n",
            "./mxl/1/11/lic.mxl,False,True,1,0,X,,,Y,,classical\n",
            "./mxl/1/11/dup.mxl,True,False,1,0,X,,,Y,,classical\n",
            "./mxl/1/11/t3.mxl,True,True,3,0-0-0,X,,,Y,,classical\n",
            "./mxl/1/11/vln.mxl,True,True,2,0-40,X,,,Y,,classical\n",
            "./mxl/1/11/flute.mxl,True,True,1,0,Minor Scales - Grade 7 Flute,,,Y,,classical\n",
            "./mxl/1/11/guitar.mxl,True,True,1,0,Etude,,,Y,,classical\n",
            "./mxl/1/11/empty.mxl,True,True,1,0,Too Short,,,Y,,classical\n",
            "./mxl/1/11/bad.mxl,True,True,1,0,Bad,,,Y,,classical\n",
            "./mxl/1/11/hb.mxl,True,True,1,6,Partita,,,Bach,,baroque\n",
            "./mxl/1/11/missing.mxl,True,True,1,0,X,,,Y,,classical\n",
        );
        fs::write(&csv_path, csv).unwrap();

        let out = tmp.join("out");
        let stats = import_pdmx(&PdmxImportOptions {
            csv: csv_path.clone(),
            mxl_root: mxl_root.clone(),
            out: out.clone(),
            limit: None,
            allow_keyboard: false,
            all_instruments: false,
            content_dedup: true,
        })
        .unwrap();
        assert_eq!(stats.rows_seen, 12);
        assert_eq!(stats.rows_kept, 2);
        assert_eq!(stats.dropped_license_conflict, 1);
        assert_eq!(stats.dropped_duplicate, 1);
        assert_eq!(stats.dropped_too_many_parts, 1);
        assert_eq!(stats.dropped_non_piano_program, 2); // vln (0-40) + hb (6)
        assert_eq!(stats.dropped_non_piano_title_keyword, 1); // flute
        assert_eq!(stats.dropped_non_piano_instrument_name, 1); // guitar
        assert_eq!(stats.dropped_no_usable_lines, 1); // empty
        assert_eq!(stats.dropped_parse_failure, 1); // bad
        assert_eq!(stats.dropped_missing_mxl_file, 1); // missing

        let m1: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("1/11/ok1.meta.json")).unwrap()).unwrap();
        assert_eq!(m1["title"], "Prelude, No. 1");
        assert_eq!(m1["composer"], "J.S. Bach");
        assert_eq!(m1["genres"], serde_json::json!(["classical", "baroque"]));

        let m2: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("1/11/ok2.meta.json")).unwrap()).unwrap();
        assert_eq!(m2["title"], "Waltz");
        assert_eq!(m2["composer"], "Chopin");
        assert_eq!(m2["genres"], serde_json::json!([]));

        // With allow_keyboard = true, Harpsichord is kept too.
        let out_kb = tmp.join("out_kb");
        let stats_kb = import_pdmx(&PdmxImportOptions {
            csv: csv_path,
            mxl_root,
            out: out_kb,
            limit: None,
            allow_keyboard: true,
            all_instruments: false,
            content_dedup: true,
        })
        .unwrap();
        assert_eq!(stats_kb.rows_kept, 3);
        assert_eq!(stats_kb.dropped_non_piano_program, 1);

        let _ = fs::remove_dir_all(&tmp);
    }
}
