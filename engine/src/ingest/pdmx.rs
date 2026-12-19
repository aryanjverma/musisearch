//! PDMX dataset importer (`PDMX.csv` + extracted `.mxl` tree -> corpus dir + `.meta.json`).

use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PdmxImportOptions {
    pub csv: PathBuf,
    pub mxl_root: PathBuf,
    pub out: PathBuf,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdmxImportStats {
    pub rows_seen: usize,
    pub rows_kept: usize,
    pub dropped_license_conflict: usize,
    pub dropped_duplicate: usize,
    pub dropped_track_count: usize,
    pub dropped_not_piano: usize,
    pub dropped_missing_mxl_path: usize,
    pub dropped_missing_mxl_file: usize,
    pub dropped_copy_error: usize,
    pub hard_linked: usize,
    pub copied: usize,
    pub hit_limit: bool,
}

impl PdmxImportStats {
    pub fn print_summary(&self) {
        let total_dropped = self.dropped_license_conflict
            + self.dropped_duplicate
            + self.dropped_track_count
            + self.dropped_not_piano
            + self.dropped_missing_mxl_path
            + self.dropped_missing_mxl_file
            + self.dropped_copy_error;
        println!(
            "PDMX import summary{}:",
            if self.hit_limit { " (stopped at --limit)" } else { "" }
        );
        println!("  rows seen:                {:>7}", self.rows_seen);
        println!("  rows kept:                {:>7}", self.rows_kept);
        println!("    hard-linked:            {:>7}", self.hard_linked);
        println!("    copied:                 {:>7}", self.copied);
        println!("  rows dropped:             {:>7}", total_dropped);
        println!("    license conflict:       {:>7}", self.dropped_license_conflict);
        println!("    duplicate:              {:>7}", self.dropped_duplicate);
        println!("    track count not 1-2:    {:>7}", self.dropped_track_count);
        println!("    not solo piano:         {:>7}", self.dropped_not_piano);
        println!("    missing mxl path:       {:>7}", self.dropped_missing_mxl_path);
        println!("    missing mxl file:       {:>7}", self.dropped_missing_mxl_file);
        println!("    copy/link error:        {:>7}", self.dropped_copy_error);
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
fn read_csv_record<R: BufRead>(reader: &mut R, buf: &mut String) -> std::io::Result<Option<Vec<String>>> {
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
            // Skip completely blank lines.
            if record.is_empty() && field.is_empty() && line.trim_end_matches(['\r', '\n']).is_empty()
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
    matches!(val.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
}

fn non_na(val: &str) -> Option<String> {
    let t = val.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") {
        None
    } else {
        Some(t.to_string())
    }
}

/// Returns true iff `tracks` indicates solo piano: every dash-separated token is either
/// a GM piano MIDI program number (0..=7) or a string containing "piano" (case-insensitive).
pub fn is_solo_piano_tracks(tracks: &str) -> bool {
    let trimmed = tracks.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("na") {
        return false;
    }
    let parts: Vec<&str> = trimmed
        .split(['-', ',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return false;
    }
    parts.iter().all(|tok| {
        if let Ok(prog) = tok.parse::<u32>() {
            prog <= 7
        } else {
            tok.to_ascii_lowercase().contains("piano")
        }
    })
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

/// Filter `PDMX.csv` and materialize the solo-piano `.mxl` files and `.meta.json` sidecars.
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
    let i_song_name = cols.get("song_name").copied();
    let i_composer = cols.get("composer_name").copied();
    let i_artist = cols.get("artist_name").copied();
    let i_genres = cols.get("genres").copied();

    fn get(row: &[String], idx: Option<usize>) -> &str {
        idx.and_then(|i| row.get(i))
            .map(String::as_str)
            .unwrap_or("")
    }

    fs::create_dir_all(&opts.out)?;
    let mut stats = PdmxImportStats::default();

    while let Some(row) = read_csv_record(&mut reader, &mut line_buf)? {
        if let Some(limit) = opts.limit
            && stats.rows_kept >= limit
        {
            stats.hit_limit = true;
            break;
        }
        stats.rows_seen += 1;

        if !is_true(get(&row, Some(i_no_lic))) {
            stats.dropped_license_conflict += 1;
            continue;
        }
        if !is_true(get(&row, Some(i_dedup))) {
            stats.dropped_duplicate += 1;
            continue;
        }
        let n_tracks = get(&row, Some(i_n_tracks)).trim().parse::<u32>().ok();
        if !matches!(n_tracks, Some(1 | 2)) {
            stats.dropped_track_count += 1;
            continue;
        }
        if !is_solo_piano_tracks(get(&row, Some(i_tracks))) {
            stats.dropped_not_piano += 1;
            continue;
        }
        let Some(rel) = normalize_mxl_rel(get(&row, Some(i_mxl))) else {
            stats.dropped_missing_mxl_path += 1;
            continue;
        };
        let Some(src) = resolve_mxl_source(&opts.mxl_root, &rel) else {
            stats.dropped_missing_mxl_file += 1;
            continue;
        };

        let dst = opts.out.join(&rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        match link_or_copy(&src, &dst) {
            Ok(true) => stats.hard_linked += 1,
            Ok(false) => stats.copied += 1,
            Err(e) => {
                tracing::warn!("failed to link/copy {} -> {}: {e}", src.display(), dst.display());
                stats.dropped_copy_error += 1;
                continue;
            }
        }

        let title = non_na(get(&row, i_title)).or_else(|| non_na(get(&row, i_song_name)));
        let composer = non_na(get(&row, i_composer)).or_else(|| non_na(get(&row, i_artist)));
        let genres = parse_genres(get(&row, i_genres));
        let meta = SidecarMeta {
            title,
            composer,
            genres,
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

    #[test]
    fn csv_handles_quotes_escapes_and_newlines() {
        let data = "a,b,c\r\n1,\"hello, \"\"world\"\"\",\"line1\nline2\"\r\n3,NA,4\n";
        let mut r = BufReader::new(Cursor::new(data.as_bytes()));
        let mut buf = String::new();
        assert_eq!(read_csv_record(&mut r, &mut buf).unwrap().unwrap(), vec!["a", "b", "c"]);
        assert_eq!(
            read_csv_record(&mut r, &mut buf).unwrap().unwrap(),
            vec!["1", "hello, \"world\"", "line1\nline2"]
        );
        assert_eq!(read_csv_record(&mut r, &mut buf).unwrap().unwrap(), vec!["3", "NA", "4"]);
        assert!(read_csv_record(&mut r, &mut buf).unwrap().is_none());
    }

    #[test]
    fn solo_piano_and_genre_parsing() {
        assert!(is_solo_piano_tracks("0"));
        assert!(is_solo_piano_tracks("0-0"));
        assert!(is_solo_piano_tracks("6"));
        assert!(is_solo_piano_tracks("0-7"));
        assert!(is_solo_piano_tracks("Acoustic Grand Piano"));
        assert!(!is_solo_piano_tracks("0-40"));
        assert!(!is_solo_piano_tracks("0-91"));
        assert!(!is_solo_piano_tracks("19"));
        assert!(!is_solo_piano_tracks("NA"));
        assert!(!is_solo_piano_tracks(""));
        assert_eq!(parse_genres("Classical-Soundtrack-classical"), vec!["classical", "soundtrack"]);
        assert_eq!(parse_genres("NA"), Vec::<String>::new());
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
        fs::write(sub.join("ok1.mxl"), b"fake-mxl-1").unwrap();
        fs::write(sub.join("ok2.mxl"), b"fake-mxl-2").unwrap();
        let csv_path = tmp.join("PDMX.csv");
        let csv = concat!(
            "mxl,subset:no_license_conflict,subset:deduplicated,n_tracks,tracks,title,song_name,composer_name,artist_name,genres\n",
            "./mxl/1/11/ok1.mxl,True,True,2,0-0,\"Prelude, No. 1\",,J.S. Bach,,Classical-Baroque\n",
            "./mxl/1/11/ok2.mxl,True,True,1,0,NA,Waltz,NA,Chopin,NA\n",
            "./mxl/1/11/lic.mxl,False,True,1,0,X,,Y,,classical\n",
            "./mxl/1/11/dup.mxl,True,False,1,0,X,,Y,,classical\n",
            "./mxl/1/11/t3.mxl,True,True,3,0-0-0,X,,Y,,classical\n",
            "./mxl/1/11/vln.mxl,True,True,2,0-40,X,,Y,,classical\n",
            "./mxl/1/11/missing.mxl,True,True,1,0,X,,Y,,classical\n",
        );
        fs::write(&csv_path, csv).unwrap();
        let out = tmp.join("out");
        let stats = import_pdmx(&PdmxImportOptions {
            csv: csv_path,
            mxl_root,
            out: out.clone(),
            limit: None,
        })
        .unwrap();
        assert_eq!(stats.rows_seen, 7);
        assert_eq!(stats.rows_kept, 2);
        assert_eq!(stats.dropped_license_conflict, 1);
        assert_eq!(stats.dropped_duplicate, 1);
        assert_eq!(stats.dropped_track_count, 1);
        assert_eq!(stats.dropped_not_piano, 1);
        assert_eq!(stats.dropped_missing_mxl_file, 1);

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

        let _ = fs::remove_dir_all(&tmp);
    }
}
