//! musisearch command-line tool.
//!
//! musisearch [--corpus DIR] index
//! musisearch [--corpus DIR] songs
//! musisearch [--corpus DIR] themes <song-id>
//! musisearch [--corpus DIR] search [--mode any|exact] --notes "60:1,62:0.5,r:1,64:1" [--genre x] [--limit n] [--json]
//! musisearch [--corpus DIR] bench [--queries N] [--len L] [--errors K] [--seed S] [--suite] [--no-brute]
//!     [--source any|melody|top] [--min-distinct N] [--instrument I]
//!   top1/top10 = the source song ranked 1st / in the top 10; top1~/top10~ also accept a hit
//!   whose matched passage is the identical melody in another score (duplicates, arrangements).
//! musisearch import-pdmx --csv <PDMX.csv> --mxl-root <DIR> --out <DIR> [--limit N] [--allow-keyboard] [--all-instruments] [--no-content-dedup]

use musisearch_engine::api::types;
use musisearch_engine::ingest::pdmx::{PdmxImportOptions, import_pdmx};
use musisearch_engine::search::{Filters, QueryNote};
use musisearch_engine::{Catalog, CatalogLoadOptions, Mode, SearchOptions, SearchRequest, search};
use std::path::PathBuf;

const USAGE: &str = "usage: musisearch [--corpus DIR] [--index-file FILE] <index | build-index --out FILE | songs | themes <id> | search [--mode any|exact] --notes \"60:1,62:0.5,r:1,64:1\" [--genre g] [--instrument i] [--limit n] [--json] | bench [--queries N] [--len L] [--errors K] [--seed S] [--suite] [--no-brute] [--source any|melody|top] [--min-distinct N] [--instrument I] | import-pdmx --csv FILE --mxl-root DIR --out DIR [--limit N] [--allow-keyboard] [--all-instruments] [--no-content-dedup]>";

/// Tiny deterministic PRNG (xorshift64*), so benchmarks are reproducible without extra deps.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

struct BenchQuery {
    song: u32,
    /// Source line and first note of the sampled passage.
    line: u32,
    start: usize,
    notes: Vec<QueryNote>,
    transpose: i32,
}

/// Which lines bench queries are sampled from.
#[derive(Clone, Copy, PartialEq, Debug)]
enum QuerySource {
    /// Every indexed line (includes bass/accompaniment; harshest).
    Any,
    /// Melody-like lines: skylines and voices, no bass lines.
    Melody,
    /// Only each song's main top line (what users usually remember).
    Top,
}

impl QuerySource {
    fn parse(s: &str) -> anyhow::Result<Self> {
        Ok(match s {
            "any" => Self::Any,
            "melody" => Self::Melody,
            "top" => Self::Top,
            o => anyhow::bail!("bad --source '{o}' (any|melody|top)"),
        })
    }
    fn accepts(self, l: &musisearch_engine::model::Line) -> bool {
        use musisearch_engine::model::LineKind;
        match self {
            Self::Any => true,
            Self::Melody => l.kind != LineKind::Bass,
            Self::Top => l.is_top,
        }
    }
}

#[derive(Clone, Copy)]
struct SampleSpec {
    len: usize,
    errors: usize,
    source: QuerySource,
    /// Skip passages with fewer distinct pitches than this (e.g. repeated-note filler).
    min_distinct: usize,
}

/// True if `line` contains, near the hit span, a passage with exactly the source's
/// intervals (and, for exact mode, the same pitch classes): an identical melody in another
/// score (duplicate upload, arrangement, quotation) that the user could not tell apart.
fn equivalent_hit(
    cat: &Catalog,
    q: &BenchQuery,
    len: usize,
    exact: bool,
    hit: &musisearch_engine::search::Hit,
) -> bool {
    if hit.song == q.song {
        return true;
    }
    let src = &cat.lines[q.line as usize].notes[q.start..q.start + len];
    let notes = &cat.lines[hit.line as usize].notes;
    // a matched line shorter than the query cannot contain the whole passage
    if notes.len() < len {
        return false;
    }
    let lo = hit.start.saturating_sub(2);
    let hi = (hit.end + 2).min(notes.len().saturating_sub(len));
    (lo..=hi).any(|s| {
        let win = &notes[s..s + len];
        let iv_eq = win.windows(2).zip(src.windows(2)).all(|(a, b)| {
            a[1].pitch as i32 - a[0].pitch as i32 == b[1].pitch as i32 - b[0].pitch as i32
        });
        iv_eq && (!exact || (win[0].pitch as i32 - src[0].pitch as i32).rem_euclid(12) == 0)
    })
}

/// Sample queries from real corpus lines (random line, random start), with an optional
/// random transposition (any-key) and `errors` wrong notes (±1–2 semitones).
fn sample_queries(
    cat: &Catalog,
    n: usize,
    spec: SampleSpec,
    instrument: Option<&str>,
    rng: &mut Rng,
) -> Vec<BenchQuery> {
    let SampleSpec {
        len,
        errors,
        source,
        min_distinct,
    } = spec;
    let pool: Vec<_> = cat
        .lines
        .iter()
        .filter(|l| l.notes.len() >= len && source.accepts(l))
        .filter(|l| {
            instrument.is_none_or(|i| {
                cat.songs[l.song as usize]
                    .meta
                    .instruments
                    .iter()
                    .any(|x| x == i)
            })
        })
        .collect();
    if pool.is_empty() {
        return vec![];
    }
    let distinct = |line: &musisearch_engine::model::Line, start: usize| {
        let mut p: Vec<u8> = line.notes[start..start + len]
            .iter()
            .map(|n| n.pitch)
            .collect();
        p.sort_unstable();
        p.dedup();
        p.len()
    };
    (0..n)
        .map(|_| {
            // resample (bounded) until the passage has enough distinct pitches
            let (mut line, mut start) = (pool[0], 0);
            for _ in 0..64 {
                line = pool[rng.below(pool.len())];
                start = rng.below(line.notes.len() - len + 1);
                if distinct(line, start) >= min_distinct {
                    break;
                }
            }
            let transpose = rng.below(13) as i32 - 6;
            let mut notes: Vec<QueryNote> = (start..start + len)
                .map(|i| {
                    let nt = &line.notes[i];
                    let d = if i + 1 < start + len {
                        line.notes[i + 1].onset - nt.onset
                    } else {
                        nt.dur
                    };
                    QueryNote {
                        midi: Some((nt.pitch as i32 + transpose).clamp(0, 127)),
                        duration: if d > 0.0 { d } else { 0.25 },
                    }
                })
                .collect();
            for _ in 0..errors {
                let i = 1 + rng.below(len - 2);
                let delta = [-2, -1, 1, 2][rng.below(4)];
                if let Some(m) = notes[i].midi.as_mut() {
                    *m = (*m + delta).clamp(0, 127);
                }
            }
            BenchQuery {
                song: line.song,
                line: line.id,
                start,
                notes,
                transpose,
            }
        })
        .collect()
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn run_bench_case(
    cat: &Catalog,
    nq: usize,
    spec: SampleSpec,
    seed: usize,
    no_brute: bool,
    par_queries: bool,
    instrument: Option<&str>,
) -> anyhow::Result<()> {
    let SampleSpec { len, errors, .. } = spec;
    let mut rng = Rng(seed as u64 | 1);
    let base = sample_queries(cat, nq, spec, instrument, &mut rng);
    anyhow::ensure!(
        !base.is_empty(),
        "no {:?} line has >= {len} notes",
        spec.source
    );
    println!(
        "\nqueries: {} x {len} notes, {errors} wrong note(s), source {:?}, instrument filter {:?}, min distinct pitches {}, seed {seed}, threads {}",
        base.len(),
        spec.source,
        instrument,
        spec.min_distinct,
        rayon::current_num_threads()
    );
    println!(
        "{:<6} {:<6} {:>9} {:>9} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>9}",
        "mode",
        "path",
        "p50 ms",
        "p95 ms",
        "p99 ms",
        "max ms",
        "top1",
        "top10",
        "top1~",
        "top10~",
        "qps(par)"
    );
    let paths: Vec<(&str, SearchOptions)> = if no_brute {
        vec![(
            "index",
            SearchOptions {
                force_index: true,
                ..Default::default()
            },
        )]
    } else {
        vec![
            (
                "index",
                SearchOptions {
                    force_index: true,
                    ..Default::default()
                },
            ),
            (
                "brute",
                SearchOptions {
                    force_brute: true,
                    ..Default::default()
                },
            ),
        ]
    };
    for mode in [Mode::Any, Mode::Exact] {
        for &(path, opts) in &paths {
            let reqs: Vec<(&BenchQuery, SearchRequest)> = base
                .iter()
                .map(|b| {
                    let mut notes = b.notes.clone();
                    if mode == Mode::Exact {
                        // undo the random transposition so exact-key queries are in the score's key
                        for n in &mut notes {
                            n.midi = n.midi.map(|m| (m - b.transpose).clamp(0, 127));
                        }
                    }
                    (
                        b,
                        SearchRequest {
                            notes,
                            mode,
                            filters: instrument.map(|i| Filters {
                                instruments: Some(vec![i.to_string()]),
                                ..Default::default()
                            }),
                            limit: Some(10),
                            max_per_song: Some(1),
                        },
                    )
                })
                .collect();
            let mut lat = Vec::with_capacity(reqs.len());
            let (mut top1, mut top10, mut eq1, mut eq10) = (0usize, 0usize, 0usize, 0usize);
            let exact = mode == Mode::Exact;
            for (b, req) in &reqs {
                let t = std::time::Instant::now();
                let out = search(cat, req, &opts).map_err(|e| anyhow::anyhow!("{e}"))?;
                lat.push(t.elapsed().as_secs_f64() * 1e3);
                let top = &out.hits[..out.hits.len().min(10)];
                top1 += usize::from(top.first().is_some_and(|h| h.song == b.song));
                top10 += usize::from(top.iter().any(|h| h.song == b.song));
                eq1 += usize::from(
                    top.first()
                        .is_some_and(|h| equivalent_hit(cat, b, len, exact, h)),
                );
                eq10 += usize::from(top.iter().any(|h| equivalent_hit(cat, b, len, exact, h)));
            }
            lat.sort_by(f64::total_cmp);
            let qps = if par_queries {
                let t = std::time::Instant::now();
                {
                    use rayon::prelude::*;
                    reqs.par_iter().for_each(|(_, r)| {
                        let _ = search(cat, r, &opts);
                    });
                }
                reqs.len() as f64 / t.elapsed().as_secs_f64()
            } else {
                0.0
            };
            let n = reqs.len() as f64;
            println!(
                "{:<6} {:<6} {:>9.3} {:>9.3} {:>9.3} {:>9.3} {:>7.1}% {:>7.1}% {:>7.1}% {:>7.1}% {:>9.1}",
                format!("{mode:?}").to_lowercase(),
                path,
                pct(&lat, 0.5),
                pct(&lat, 0.95),
                pct(&lat, 0.99),
                lat.last().copied().unwrap_or(0.0),
                100.0 * top1 as f64 / n,
                100.0 * top10 as f64 / n,
                100.0 * eq1 as f64 / n,
                100.0 * eq10 as f64 / n,
                qps
            );
        }
    }
    Ok(())
}

fn bench(
    cat: &Catalog,
    load_stats: &musisearch_engine::ingest::LoadStats,
    args: &[String],
) -> anyhow::Result<()> {
    let get = |k: &str, d: usize| -> usize {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (nq, len, errors, seed) = (
        get("--queries", 200),
        get("--len", 8),
        get("--errors", 0),
        get("--seed", 42),
    );
    let no_brute = args.iter().any(|a| a == "--no-brute");
    let source = match args.iter().position(|a| a == "--source") {
        Some(i) => QuerySource::parse(args.get(i + 1).map(String::as_str).unwrap_or(""))?,
        None => QuerySource::Any,
    };
    let min_distinct = get("--min-distinct", 1);
    let suite = args.iter().any(|a| a == "--suite");
    let no_par = args.iter().any(|a| a == "--no-par");
    let instrument = args
        .iter()
        .position(|a| a == "--instrument")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.to_lowercase());
    let instrument = instrument.as_deref();
    print_index_stats(cat, load_stats);
    let empty_songs = cat.songs.iter().filter(|s| s.lines.is_empty()).count();
    if empty_songs > 0 {
        println!("songs with 0 lines: {empty_songs}");
    }
    if suite {
        for l in [6, 8, 12] {
            for e in [0, 1] {
                let spec = SampleSpec {
                    len: l,
                    errors: e,
                    source,
                    min_distinct,
                };
                run_bench_case(cat, nq, spec, seed, no_brute, !no_par, instrument)?;
            }
        }
    } else {
        anyhow::ensure!(len >= 4, "--len must be >= 4");
        anyhow::ensure!(errors == 0 || len >= 3, "--errors needs --len >= 3");
        let spec = SampleSpec {
            len,
            errors,
            source,
            min_distinct,
        };
        run_bench_case(cat, nq, spec, seed, no_brute, !no_par, instrument)?;
    }
    Ok(())
}

fn parse_notes(s: &str) -> anyhow::Result<Vec<QueryNote>> {
    s.split(',')
        .filter(|t| !t.trim().is_empty())
        .map(|tok| {
            let (p, d) = tok.trim().split_once(':').unwrap_or((tok.trim(), "1"));
            let duration: f64 = d
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("bad duration in '{tok}'"))?;
            let midi = match p.trim() {
                "r" | "R" => None,
                x => Some(
                    x.parse::<i32>()
                        .map_err(|_| anyhow::anyhow!("bad pitch in '{tok}'"))?,
                ),
            };
            Ok(QueryNote { midi, duration })
        })
        .collect()
}

fn run_build_index(corpus: &std::path::Path, args: &[String]) -> anyhow::Result<()> {
    let mut out: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().map(PathBuf::from),
            other => anyhow::bail!("unknown argument '{other}'\n{USAGE}"),
        }
    }
    let out = out.ok_or_else(|| anyhow::anyhow!("build-index needs --out FILE"))?;
    let (cat, stats) = Catalog::build_and_save(corpus, &out)?;
    print_index_stats(&cat, &stats);
    let size = std::fs::metadata(&out)?.len();
    println!("snapshot: {} ({} bytes)", out.display(), size);
    Ok(())
}

fn run_import_pdmx(args: &[String]) -> anyhow::Result<()> {
    let mut csv: Option<PathBuf> = None;
    let mut mxl_root: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut limit: Option<usize> = None;
    let mut allow_keyboard = false;
    let mut all_instruments = false;
    let mut content_dedup = true;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--csv" => csv = it.next().map(PathBuf::from),
            "--mxl-root" => mxl_root = it.next().map(PathBuf::from),
            "--out" => out = it.next().map(PathBuf::from),
            "--limit" => {
                limit = Some(
                    it.next()
                        .ok_or_else(|| anyhow::anyhow!("--limit needs a number"))?
                        .parse()?,
                );
            }
            "--allow-keyboard" => allow_keyboard = true,
            "--all-instruments" => all_instruments = true,
            "--no-content-dedup" => content_dedup = false,
            other => anyhow::bail!("unknown argument '{other}'\n{USAGE}"),
        }
    }
    let stats = import_pdmx(&PdmxImportOptions {
        csv: csv.ok_or_else(|| anyhow::anyhow!("--csv is required"))?,
        mxl_root: mxl_root.ok_or_else(|| anyhow::anyhow!("--mxl-root is required"))?,
        out: out.ok_or_else(|| anyhow::anyhow!("--out is required"))?,
        limit,
        allow_keyboard,
        all_instruments,
        content_dedup,
    })?;
    stats.print_summary();
    Ok(())
}

fn memory_mb() -> Option<(f64, f64)> {
    #[cfg(windows)]
    {
        let pid = std::process::id();
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "$p = Get-Process -Id {pid}; Write-Output \"$($p.WorkingSet64) $($p.PeakWorkingSet64)\""
                ),
            ])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        let mut it = s.split_whitespace();
        let ws: u64 = it.next()?.parse().ok()?;
        let peak: u64 = it.next()?.parse().ok()?;
        Some((
            ws as f64 / (1024.0 * 1024.0),
            peak as f64 / (1024.0 * 1024.0),
        ))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn print_index_stats(cat: &Catalog, stats: &musisearch_engine::ingest::LoadStats) {
    let ival_postings = cat.interval_idx.posting_count();
    let abs_postings = cat.abs_idx.posting_count();
    let ival_max = cat.interval_idx.max_posting_len();
    let abs_max = cat.abs_idx.max_posting_len();
    println!(
        "{} songs, {} lines, {} notes, {} interval grams ({} postings, max {}), {} abs grams ({} postings, max {}), built in {} ms",
        cat.songs.len(),
        cat.lines.len(),
        cat.note_count,
        cat.interval_idx.len(),
        ival_postings,
        ival_max,
        cat.abs_idx.len(),
        abs_postings,
        abs_max,
        cat.build_ms
    );
    if let Some((ws, peak)) = memory_mb() {
        println!("working set: {ws:.1} MiB (peak: {peak:.1} MiB)");
    }
    let fail_pct = if stats.total_files > 0 {
        100.0 * stats.failed_files as f64 / stats.total_files as f64
    } else {
        0.0
    };
    println!(
        "files: {} total, {} loaded, {} failed ({fail_pct:.2}%)",
        stats.total_files, stats.loaded_files, stats.failed_files
    );
    if !stats.failure_reasons.is_empty() {
        let mut reasons: Vec<_> = stats.failure_reasons.iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        println!("failure reasons:");
        for (reason, count) in reasons.into_iter().take(20) {
            println!("  {:>6}  {reason}", count);
        }
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut corpus = std::env::var_os("MUSISEARCH_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../corpus"));
    let mut index_file: Option<PathBuf> = None;
    if let Some(i) = args.iter().position(|a| a == "--corpus") {
        anyhow::ensure!(i + 1 < args.len(), "--corpus needs a value");
        corpus = PathBuf::from(args.remove(i + 1));
        args.remove(i);
    }
    if let Some(i) = args.iter().position(|a| a == "--index-file") {
        anyhow::ensure!(i + 1 < args.len(), "--index-file needs a value");
        index_file = Some(PathBuf::from(args.remove(i + 1)));
        args.remove(i);
    }
    let Some(cmd) = args.first().cloned() else {
        println!("{USAGE}");
        return Ok(());
    };
    if cmd == "import-pdmx" {
        return run_import_pdmx(&args[1..]);
    }
    if cmd == "build-index" {
        return run_build_index(&corpus, &args[1..]);
    }
    let (cat, load_stats) = if index_file.is_some() {
        let (cat, _, stats) = Catalog::load_or_build_with_stats(
            &corpus,
            &CatalogLoadOptions {
                index_file,
                rebuild: false,
            },
        )?;
        (cat, stats)
    } else {
        Catalog::build_with_stats(&corpus)?
    };
    match cmd.as_str() {
        "index" => {
            print_index_stats(&cat, &load_stats);
        }
        "songs" => {
            for s in &cat.songs {
                let sum = types::song_summary(s);
                println!(
                    "{:<32} {:<45} {:<22} key={:<18} time={:<5} tempo={:<6} measures={:<4} lines={:<3} themes={}",
                    s.id,
                    sum.title,
                    sum.composer.unwrap_or_default(),
                    sum.key_name.unwrap_or_else(|| "-".into()),
                    sum.time_signature
                        .map(|t| format!("{}/{}", t.beats, t.beat_type))
                        .unwrap_or_else(|| "-".into()),
                    sum.tempo_bpm
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "-".into()),
                    sum.measure_count,
                    sum.line_count,
                    sum.theme_count
                );
                for l in cat.song_lines(s) {
                    let head: Vec<String> = l
                        .notes
                        .iter()
                        .take(12)
                        .map(|n| n.pitch.to_string())
                        .collect();
                    println!(
                        "    line {:<4} {:<8} part={:<18} staff={:<4} voice={:<4} track={:<4} top={:<5} notes={:<5} [{}]",
                        l.id,
                        format!("{:?}", l.kind),
                        l.part.clone().unwrap_or_default(),
                        l.staff.map(|x| x.to_string()).unwrap_or_default(),
                        l.voice.clone().unwrap_or_default(),
                        l.track.map(|x| x.to_string()).unwrap_or_default(),
                        l.is_top,
                        l.notes.len(),
                        head.join(" ")
                    );
                }
            }
        }
        "themes" => {
            let id = args
                .get(1)
                .ok_or_else(|| anyhow::anyhow!("themes needs a song id"))?;
            let s = cat
                .song(id)
                .ok_or_else(|| anyhow::anyhow!("no song '{id}'"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&types::song_detail(&cat, s).themes)?
            );
        }
        "search" => {
            let mut mode = Mode::Any;
            let mut notes = None;
            let mut genres = vec![];
            let mut instruments = vec![];
            let mut limit = 10;
            let mut json = false;
            let mut it = args.iter().skip(1);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--mode" => {
                        mode = match it.next().map(String::as_str) {
                            Some("exact") => Mode::Exact,
                            Some("any") => Mode::Any,
                            other => anyhow::bail!("bad --mode {other:?}"),
                        }
                    }
                    "--notes" => {
                        notes = Some(parse_notes(
                            it.next()
                                .ok_or_else(|| anyhow::anyhow!("--notes needs a value"))?,
                        )?)
                    }
                    "--genre" => genres.push(it.next().cloned().unwrap_or_default()),
                    "--instrument" => instruments.push(it.next().cloned().unwrap_or_default()),
                    "--limit" => limit = it.next().and_then(|x| x.parse().ok()).unwrap_or(10),
                    "--json" => json = true,
                    other => anyhow::bail!("unknown argument {other}\n{USAGE}"),
                }
            }
            let req = SearchRequest {
                notes: notes.ok_or_else(|| anyhow::anyhow!("--notes is required"))?,
                mode,
                filters: Some(Filters {
                    genres: Some(genres),
                    instruments: Some(instruments),
                    ..Default::default()
                }),
                limit: Some(limit),
                max_per_song: None,
            };
            let out = search(&cat, &req, &SearchOptions::default())
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let resp = types::search_response(&cat, &out);
            if json {
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else {
                println!(
                    "{} results in {:.2} ms ({} candidates)",
                    resp.results.len(),
                    resp.took_ms,
                    resp.candidates_considered
                );
                for r in &resp.results {
                    println!(
                        "#{:<2} {:.3} {:<40} line {:<3} {:<7} m.{}:{} - m.{}:{}  t={:+}  pitch={:.2} rhythm={:.2} theme={:.2} top={}{}",
                        r.rank,
                        r.score,
                        r.song.title,
                        r.line.line_id,
                        format!("{:?}", r.line.kind).to_lowercase(),
                        r.span.start_measure_label,
                        r.span.start_beat,
                        r.span.end_measure_label,
                        r.span.end_beat,
                        r.transposition,
                        r.score_breakdown.pitch,
                        r.score_breakdown.rhythm,
                        r.score_breakdown.theme,
                        r.score_breakdown.top_line,
                        r.theme_id
                            .map(|t| format!(" theme={t}"))
                            .unwrap_or_default()
                    );
                }
            }
        }
        "bench" => bench(&cat, &load_stats, &args[1..])?,
        _ => anyhow::bail!("unknown command '{cmd}'\n{USAGE}"),
    }
    Ok(())
}
