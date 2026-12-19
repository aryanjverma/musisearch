# musisearch — Scale Benchmarks (PDMX Solo Piano)

Benchmarks of the Rust search engine (`musisearch` / `musisearch-server`) against real public-domain MusicXML scores from **PDMX** (Zenodo record `15571083`, CC BY 4.0).

## 1. Hardware & Environment

| Component | Spec |
|---|---|
| CPU | Intel Core Ultra 7 258V (8 cores / 8 threads) |
| RAM | 31.57 GiB |
| OS | Windows (NTFS, local SSD) |
| Build profile | `cargo build --release` |
| Data location | `C:\Users\aryan\musisearch-data\` (outside repository) |
| Benchmark settings | `--queries 500 --seed 42` across `len ∈ {6, 8, 12}` and `errors ∈ {0, 1}` (8 rayon threads) |

## 2. Dataset & Import Counts

Source files downloaded from [zenodo.org/records/15571083](https://zenodo.org/records/15571083):
- `PDMX.csv` — 225,399,738 bytes (MD5 `30392ccf38bb63ce70e7afae70f9c88c`)
- `mxl.tar.gz` — 1,894,335,797 bytes (MD5 `49ffd75ecf5489c0be6d41182eb11ff7`), extracting to 254,035 `.mxl` files

Filter criteria (`musisearch import-pdmx`):
- `subset:no_license_conflict == True`
- `subset:deduplicated == True`
- `n_tracks` in `{1, 2}`
- Every dash-separated token in `tracks` is a General MIDI piano program (`0..=7`) or contains `"piano"` (case-insensitive)
- Sidecar `<stem>.meta.json` generated with `title` (fallback `song_name`), `composer` (`composer_name`, fallback `artist_name`), and lowercase deduplicated `genres` (split from `genres` column)
- Files are hard-linked into the output directory preserving relative sharded paths (`<a/b/hash>.mxl`)

| Corpus | Rows seen | Kept | Dropped: license | Dropped: duplicate | Dropped: tracks ≠ 1–2 | Dropped: not piano | Dropped: missing mxl path | Dropped: missing file |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `pdmx-piano-1k` (`--limit 1000`) | 7,644 | 1,000 | 962 | 4,569 | 691 | 422 | 0 | 0 |
| `pdmx-piano-10k` (`--limit 10000`) | 66,736 | 10,000 | 8,294 | 38,518 | 6,234 | 3,689 | 1 | 0 |
| `pdmx-piano-all` | 254,077 | 39,063 | 31,221 | 145,502 | 23,971 | 14,317 | 3 | 0 |

All kept files were hard-linked (0 copies, 0 link/copy errors).

### v2 Solo-Piano Filter (`pdmx-piano-v2-*`)

The v2 importer tightens solo-piano filtering using every available signal and drops empty scores at import time (plus defense-in-depth skipping in `ingest::load_corpus_with_stats`):
- **CSV MIDI programs (`tracks`):** `0..=5` classified as piano; `6..=8` (harpsichord, clavinet, celesta) and `16..=20` (organs) classified as keyboard and gated behind `--allow-keyboard` (off by default); all others rejected.
- **MusicXML `<part-list>` & `<staves>`:** parses `<part-name>`, `<score-instrument><instrument-name>`, `<midi-instrument><midi-program>` (1-based) / `<midi-channel>` (channel 10 rejected), and `<attributes><staves>`. Rejects `> 2` parts or `> 2` total staves, numbered 2-piano/4-hands pairs (`Piano 1`/`Piano 2`, `Primo`/`Secondo`), non-piano names/programs, unnamed 1-staff scores (mostly ABC folk/fiddle tunes defaulting to GM program 0), and unnamed 2-part `(1, 1)` scores.
- **Title, subtitle, tags, and vocal-line checks:** rejects non-piano instruments, multi-piano/4-hands/ensemble keywords, Spanish vocal harmony labels (`2da voz`, etc.), `leadsheet` and high-confidence non-piano tags (respecting explicit solo-piano overrides like `for piano` / `Piano Arr.`), and 1-staff scores with `n_lyrics >= 4` and `>= 50%` lyric-to-note ratio.
- **Empty scores:** parses each candidate with `split_lines(&score)` and drops files yielding no line with `>= MIN_LINE_NOTES` (4) notes.

| Corpus | Rows seen | Kept | Dropped: license | Dropped: duplicate | Dropped: parts/staves | Dropped: program | Dropped: inst. name | Dropped: title/tags | Dropped: missing path | Dropped: parse fail | Dropped: no usable lines |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `pdmx-piano-v2-1k` (`--limit 1000`)\* | 22,506 | 1,000 | 2,850 | 13,215 | 2,057 | 1,306 | 1,221 | 83 | 0 | 0 | 1 |
| `pdmx-piano-v2-10k` (`--limit 10000`)\* | 163,468 | 10,000 | 20,173 | 93,415 | 15,975 | 9,457 | 13,147 | 528 | 2 | 0 | 9 |
| `pdmx-piano-v2-all` | 254,077 | 16,105 | 31,221 | 145,502 | 24,765 | 14,725 | 20,892 | 852 | 3 | 0 | 12 |

*\* For `--limit` runs, `rows seen` includes unconsumed tail candidates from the final 1,024-row parallel batch after hitting `--limit`.*

All kept v2 files were hard-linked (0 copies, 0 missing files, 0 parse failures, 0 copy/link errors). Because v2 removes sparse monophonic folk tunes and vocal melody lines, per-song density rises sharply: `pdmx-piano-v2-1k` holds 6,077 lines / 1,026,075 notes (vs 3,582 / 638,434 in v1) and `pdmx-piano-v2-10k` holds 61,147 lines / 10,521,887 notes (vs 34,415 / 6,092,830 in v1), both with **0 failed and 0 empty scores**.

Seeded precision/recall audit on `pdmx-piano-v2-all` vs v1 (`seed=123`, 100 random kept + 50 random v1→v2 dropped):
- **Precision:** **99.0% (99/100 kept)**. Only 1 clear non-piano leak (`St. Thomas by Sonny Rollins`, 1-staff `Piano` tagged `altosax-stthomas-sonnyrollins`). (Round 1 on `seed=42` measured 95/100 before adding the 1-staff lyric ratio, `leadsheet`/instrument tag, and `2da voz` checks.)
- **Estimated recall on v1 pool:** **~97.2%**. 49/50 sampled v1→v2 drops were true non-piano scores (45 unnamed ABC folk/fiddle tunes, 1 Soprano/Bass+Piano 3-staff score, 1 `Staff`/`Tempo Track` template, 1 lyric-heavy `Treble` vocal part, 1 `Drumset` disguised as GM program 0); 1/50 was a rare 4-staff solo piano work (`Gaspard de la nuit`, Ravel).

## 3. Ingestion & Index Size

Parse failure rate across all three corpora was **0.00%** (every `.mxl` archive unpacked and parsed cleanly without hitting MusicXML parser errors).

| Corpus | Files loaded | Failed | Songs w/ 0 lines | Lines | Notes | Interval grams (postings, max list) | Abs grams (postings, max list) |
|---|---:|---:|---:|---:|---:|---|---|
| `pdmx-piano-1k` | 1,000 | 0 (0.00%) | 12 | 3,582 | 638,434 | 31,730 (627,688, max 31,731) | 83,862 (627,688, max 4,502) |
| `pdmx-piano-10k` | 10,000 | 0 (0.00%) | 79 | 34,415 | 6,092,830 | 80,772 (5,989,585, max 295,241) | 327,719 (5,989,585, max 36,959) |
| `pdmx-piano-all` | 39,063 | 0 (0.00%) | 286 | 135,183 | 24,416,044 | 128,904 (24,010,495, max 1,160,751) | 660,278 (24,010,495, max 138,208) |

The single largest interval 3-gram posting list reaches **1,160,751** postings (~4.8% of the entire 24.4M-note corpus), driven by repeated notes (`[0, 0, 0]`) and common scale figures.

### Build Time & Memory (Final / Stage 2)

| Corpus | Total build | `load_ms` | `lines_ms` | `assemble_ms` | `themes_ms` | `index_ms` | Working set (steady) | Peak working set |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `pdmx-piano-1k` | 673 ms | 554 ms | 20 ms | 13 ms | 25 ms | 57 ms | 61.2 MiB | 70.8 MiB |
| `pdmx-piano-10k` | 8,181 ms | 6,013 ms | 220 ms | 196 ms | 1,190 ms | 554 ms | 467.8 MiB | 595.4 MiB |
| `pdmx-piano-all` | 37,445 ms | 25,586 ms | 1,016 ms | 2,341 ms | 3,777 ms | 4,686 ms | 1,869.7 MiB | 2,344.7 MiB |

File reading, zip extraction, and XML parsing (`load_ms`) dominate cold startup at 68% of total build time.

## 4. Optimizations & Before/After Impact

Two optimization stages were measured on the identical 500-query suite (`seed 42`):

- **Stage 1 (Lossless — bit-identical recall):**
  1. Reordered `Note` fields (`onset`, `dur`, `beat`, `measure`, `pitch`) to shrink `Note` from 40 bytes to 32 bytes (saves ~195 MiB across 24.4M notes with zero precision loss).
  2. Converted `NgramIndex` from `FxHashMap<u32, Vec<Posting>>` to a contiguous CSR layout (`postings: Vec<Posting>` + `offsets: FxHashMap<u32, (u32, u32)>`), eliminating 660k+ separate heap allocations.
  3. Replaced `FxHashMap<(u32, i32), u32>` diagonal voting and 5× neighbor hash lookups with packed `(line, diag)` `u64` sorting, run-length encoding, a two-pointer sliding window across `±DIAG_SPREAD`, per-line suppression, and a bounded top-300 min-heap.
  4. Added `Filters::is_empty()` fast path so unfiltered queries skip building per-song/per-line allow bitmasks and summing `filtered_notes` across all 135k lines.
  5. Added reusable `SwScratch` DP buffers for Smith–Waterman, stack-allocated bitmasks in `note_pairs` and `theme_overlap`, stack-allocated array in `median_diffs`, allocation-free `rhythm_score`, and sequential verification over ≤300 tiny windows (avoiding per-query rayon dispatch contention).
  6. Replaced `Vec` allocation in `themes::interval_ok` with a stack-allocated `[i8; 6]`.

- **Stage 2 (Memory + High-Frequency Gram Pruning):**
  1. Built `interval_idx` and `abs_idx` sequentially (each already parallelized internally with rayon) to avoid holding both temporary sort buffers in RAM simultaneously.
  2. Sorted active query grams ascending by posting-list length and skipped grams above `MAX_GRAM_POSTINGS = 100_000` when at least `MIN_ACTIVE_GRAMS = 3` rarer grams remain. Documented in `docs/DESIGN.md` §3.

### Before / After on `pdmx-piano-all` (39,063 songs, 24.4M notes)

| Query (`mode`) | Stage | p50 ms | p95 ms | p99 ms | max ms | top-1 | top-10 | QPS (par) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 8 notes, 0 err (`any`) | Baseline | 21.058 | 320.777 | 516.324 | 575.293 | 65.0% | 81.0% | 53.4 |
| 8 notes, 0 err (`any`) | Stage 1 (lossless) | 6.853 | 66.761 | 122.162 | 151.292 | 65.0% | 81.0% | 240.3 |
| 8 notes, 0 err (`any`) | **Stage 2 (final)** | **5.441** | **10.323** | **63.219** | **92.149** | **68.4%** | **86.0%** | **457.1** |
| 8 notes, 1 err (`any`) | Baseline | 13.627 | 217.855 | 408.999 | 428.122 | 15.4% | 25.4% | 88.1 |
| 8 notes, 1 err (`any`) | Stage 1 (lossless) | 5.816 | 32.347 | 92.057 | 98.185 | 15.4% | 25.4% | 386.0 |
| 8 notes, 1 err (`any`) | **Stage 2 (final)** | **4.216** | **7.740** | **28.117** | **31.455** | **15.8%** | **26.2%** | **645.7** |
| 12 notes, 0 err (`any`) | Baseline | 48.367 | 519.032 | 758.136 | 965.279 | 81.8% | 88.6% | —* |
| 12 notes, 0 err (`any`) | Stage 1 (lossless) | 10.933 | 124.266 | 195.756 | 250.905 | 81.8% | 88.6% | 126.9 |
| 12 notes, 0 err (`any`) | **Stage 2 (final)** | **6.734** | **12.332** | **30.867** | **83.541** | **89.4%** | **96.6%** | **477.6** |
| 12 notes, 1 err (`any`) | Baseline | 33.198 | 370.303 | 506.737 | 745.562 | 69.0% | 81.4% | 41.1 |
| 12 notes, 1 err (`any`) | Stage 1 (lossless) | 7.709 | 69.958 | 103.256 | 157.169 | 69.0% | 81.4% | 222.8 |
| 12 notes, 1 err (`any`) | **Stage 2 (final)** | **6.430** | **10.780** | **13.104** | **16.907** | **72.8%** | **86.4%** | **564.7** |
| 12 notes, 0 err (`exact`) | Baseline | 9.513 | 52.852 | 77.028 | 130.956 | 89.2% | 94.2% | 158.9 |
| 12 notes, 0 err (`exact`) | Stage 1 (lossless) | 4.581 | 12.729 | 18.804 | 28.723 | 89.2% | 94.2% | 615.0 |
| 12 notes, 0 err (`exact`) | **Stage 2 (final)** | **3.209** | **7.028** | **9.108** | **14.377** | **92.2%** | **97.2%** | **911.6** |

*\* Baseline 12/0 `any` QPS run overlapped a host sleep event and was discarded (0.1 QPS).*

Stage 2 achieved **up to 42× lower p95 latency** and **+7.6 / +8.0 pp higher top-1 / top-10 recall** on `12 notes, 0 err (any)` because pruning ultra-common grams prevents tied repeated-note/scale hits from evicting the true song out of the top 300 candidates.

## 5. Final Benchmark Tables (Stage 2)

### `pdmx-piano-1k` (1,000 songs, 3,582 lines, 638,434 notes)

| Query | Mode | Path | p50 ms | p95 ms | p99 ms | max ms | top-1 | top-10 | QPS (par) |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| 6 notes, 0 err | any | index | 0.696 | 1.845 | 2.591 | 2.695 | 64.8% | 88.2% | 5,136.6 |
| 6 notes, 0 err | any | brute | 10.770 | 13.430 | 14.818 | 24.532 | 67.4% | 92.4% | 104.2 |
| 6 notes, 0 err | exact | index | 0.310 | 0.751 | 0.951 | 1.382 | 85.2% | 95.8% | 12,429.4 |
| 6 notes, 0 err | exact | brute | 7.211 | 8.654 | 9.984 | 10.552 | 87.4% | 97.6% | 143.6 |
| 6 notes, 1 err | any | index | 0.646 | 0.996 | 1.641 | 2.224 | 13.0% | 26.0% | 7,407.2 |
| 6 notes, 1 err | any | brute | 10.668 | 12.935 | 14.647 | 15.393 | 23.6% | 50.8% | 105.2 |
| 6 notes, 1 err | exact | index | 0.120 | 0.706 | 0.904 | 1.007 | 21.8% | 44.2% | 15,374.5 |
| 6 notes, 1 err | exact | brute | 7.891 | 9.394 | 10.128 | 11.503 | 34.2% | 72.4% | 145.5 |
| 8 notes, 0 err | any | index | 1.087 | 2.731 | 3.878 | 4.729 | 84.6% | 92.0% | 3,319.1 |
| 8 notes, 0 err | any | brute | 15.318 | 17.865 | 19.103 | 20.365 | 86.8% | 97.2% | 74.0 |
| 8 notes, 0 err | exact | index | 0.564 | 0.954 | 1.104 | 1.282 | 93.2% | 97.2% | 7,866.7 |
| 8 notes, 0 err | exact | brute | 9.568 | 10.802 | 11.473 | 13.397 | 95.2% | 99.2% | 112.0 |
| 8 notes, 1 err | any | index | 0.869 | 1.687 | 2.651 | 3.749 | 48.2% | 66.6% | 4,517.1 |
| 8 notes, 1 err | any | brute | 14.771 | 17.397 | 17.947 | 20.366 | 54.4% | 81.8% | 73.0 |
| 8 notes, 1 err | exact | index | 0.336 | 0.885 | 1.082 | 1.645 | 76.4% | 92.8% | 10,061.5 |
| 8 notes, 1 err | exact | brute | 10.250 | 12.444 | 13.420 | 14.780 | 79.0% | 97.2% | 107.2 |
| 12 notes, 0 err | any | index | 1.621 | 3.887 | 5.037 | 6.604 | 92.4% | 94.0% | 2,156.4 |
| 12 notes, 0 err | any | brute | 24.046 | 27.016 | 27.823 | 39.861 | 97.4% | 99.8% | 42.9 |
| 12 notes, 0 err | exact | index | 0.967 | 1.414 | 1.847 | 2.225 | 99.2% | 99.8% | 4,272.9 |
| 12 notes, 0 err | exact | brute | 14.932 | 17.293 | 19.773 | 21.231 | 99.2% | 99.8% | 71.4 |
| 12 notes, 1 err | any | index | 1.478 | 3.137 | 4.648 | 5.145 | 87.6% | 92.2% | 2,350.1 |
| 12 notes, 1 err | any | brute | 25.187 | 28.691 | 30.806 | 39.041 | 91.0% | 97.8% | 43.3 |
| 12 notes, 1 err | exact | index | 0.876 | 1.233 | 1.533 | 1.817 | 96.2% | 98.2% | 5,112.8 |
| 12 notes, 1 err | exact | brute | 14.621 | 16.593 | 21.493 | 26.046 | 97.6% | 99.4% | 68.3 |

### `pdmx-piano-10k` (10,000 songs, 34,415 lines, 6,092,830 notes, index path)

| Query | Mode | p50 ms | p95 ms | p99 ms | max ms | top-1 | top-10 | QPS (par) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 6 notes, 0 err | any | 1.552 | 8.605 | 19.820 | 21.671 | 44.4% | 69.6% | 1,394.6 |
| 6 notes, 0 err | exact | 0.823 | 2.195 | 3.345 | 3.719 | 67.0% | 85.8% | 4,309.4 |
| 6 notes, 1 err | any | 1.015 | 3.090 | 8.101 | 15.393 | 4.2% | 7.8% | 2,982.6 |
| 6 notes, 1 err | exact | 0.695 | 1.241 | 2.106 | 2.951 | 10.6% | 22.4% | 6,408.2 |
| 8 notes, 0 err | any | 1.952 | 5.305 | 15.493 | 21.605 | 77.2% | 91.0% | 1,537.4 |
| 8 notes, 0 err | exact | 0.977 | 2.675 | 3.810 | 6.144 | 84.6% | 91.2% | 3,454.6 |
| 8 notes, 1 err | any | 1.565 | 3.481 | 4.334 | 8.929 | 28.4% | 39.6% | 2,244.3 |
| 8 notes, 1 err | exact | 0.716 | 1.981 | 2.627 | 3.624 | 46.4% | 65.6% | 4,536.4 |
| 12 notes, 0 err | any | 3.105 | 6.034 | 9.082 | 22.123 | 92.6% | 97.2% | 1,133.7 |
| 12 notes, 0 err | exact | 1.329 | 4.007 | 5.536 | 6.536 | 93.8% | 96.4% | 2,349.6 |
| 12 notes, 1 err | any | 2.843 | 5.314 | 7.550 | 9.617 | 82.6% | 92.6% | 1,328.2 |
| 12 notes, 1 err | exact | 1.225 | 3.382 | 4.112 | 5.231 | 89.0% | 93.8% | 2,664.7 |

### `pdmx-piano-all` (39,063 songs, 135,183 lines, 24,416,044 notes, index path)

| Query | Mode | p50 ms | p95 ms | p99 ms | max ms | top-1 | top-10 | QPS (par) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 6 notes, 0 err | any | 4.639 | 57.443 | 82.750 | 86.682 | 31.8% | 56.4% | 371.0 |
| 6 notes, 0 err | exact | 1.496 | 6.361 | 9.837 | 22.318 | 52.0% | 78.6% | 1,243.4 |
| 6 notes, 1 err | any | 2.986 | 7.767 | 29.863 | 81.061 | 1.8% | 3.6% | 723.8 |
| 6 notes, 1 err | exact | 1.040 | 3.527 | 5.584 | 10.427 | 4.4% | 11.8% | 1,772.0 |
| 8 notes, 0 err | any | 5.441 | 10.323 | 63.219 | 92.149 | 68.4% | 86.0% | 457.1 |
| 8 notes, 0 err | exact | 1.938 | 5.693 | 8.669 | 10.169 | 81.6% | 91.4% | 959.3 |
| 8 notes, 1 err | any | 4.216 | 7.740 | 28.117 | 31.455 | 15.8% | 26.2% | 645.7 |
| 8 notes, 1 err | exact | 1.485 | 4.375 | 5.559 | 17.345 | 30.2% | 51.6% | 1,546.9 |
| 12 notes, 0 err | any | 6.734 | 12.332 | 30.867 | 83.541 | 89.4% | 96.6% | 477.6 |
| 12 notes, 0 err | exact | 3.209 | 7.028 | 9.108 | 14.377 | 92.2% | 97.2% | 911.6 |
| 12 notes, 1 err | any | 6.430 | 10.780 | 13.104 | 16.907 | 72.8% | 86.4% | 564.7 |
| 12 notes, 1 err | exact | 2.571 | 6.122 | 7.364 | 22.768 | 86.6% | 94.2% | 1,084.9 |

Brute force was skipped on `10k` and `all` (`--no-brute`) because scanning 6M–24M notes per query × 6,000 queries would take hours.

## 6. Live HTTP `/api/search` Latency (`pdmx-piano-all`, port 8090)

`musisearch-server` startup build time: **49,451 ms**. Working set: **1,873.5 MiB** (peak: **2,350.0 MiB**).

| Query | HTTP RTT ms | Server `tookMs` | Candidates | Top result (score) |
|---|---:|---:|---:|---|
| Twinkle (`any`, 7 notes) | 42.07 | 9.31 | 300 | Twinkle test (1.0) |
| Twinkle (`exact`, 7 notes) | 6.54 | 3.48 | 300 | Twinkle test (1.0) |
| Für Elise opening (`any`, 9 notes) | 18.62 | 10.55 | 300 | Für Elise (0.987) |
| Ode to Joy (`any`, 10 notes, `genres: ["classical"]`) | 38.03 | 34.05 | 300 | Oda do radości (1.0) |
| C major scale (`any`, 8 notes, high-freq grams) | 21.12 | 17.92 | 300 | Minor Scales and Arpeggios - Grade 7 Flute (0.909) |

*(Note: Ode to Joy's higher `tookMs` reflects scanning all 39k songs/135k lines for the genre filter.)*

## 6b. Realistic Evaluation (query source + duplicate-aware recall)

The earlier tables sample queries from **every** indexed line, including bass and accompaniment lines, and count a hit as correct only if it is the exact source score. Two `bench` options make the numbers closer to real use:

- `--source any|melody|top` picks which lines queries are sampled from:
  - `any`: every line (the earlier behavior).
  - `melody`: skylines and voices, excluding bass lines.
  - `top`: each song's main top line.
- `--min-distinct N` skips passages with fewer than N distinct pitches, such as repeated-note filler that nobody would search for.
- New columns `top1~` / `top10~` also count a hit as correct when its matched passage is the **identical melody** (same intervals; in exact mode also the same pitch class) in another score. PDMX still has many duplicate uploads and arrangements after deduplication, and a user could not tell those apart.

`pdmx-piano-10k`, index path, 300 queries, seed 42 (`--no-brute --no-par`):

| Source | Query | Mode | p50 ms | p95 ms | top-1 | top-10 | top-1~ | top-10~ |
|---|---|---|---:|---:|---:|---:|---:|---:|
| any, min-distinct 1 | 8 notes, 0 err | any | 4.8 | 14.9 | 79.3% | 93.3% | 94.7% | 98.7% |
| any, min-distinct 1 | 8 notes, 1 err | any | 2.6 | 6.0 | 31.3% | 43.7% | 34.7% | 49.0% |
| any, min-distinct 1 | 12 notes, 1 err | any | 5.1 | 9.5 | 80.7% | 91.7% | 84.0% | 93.3% |
| top, min-distinct 3 | 8 notes, 0 err | any | 12.8 | 25.9 | 78.0% | 97.0% | 98.0% | 99.7% |
| top, min-distinct 3 | 8 notes, 0 err | exact | 6.5 | 17.4 | 90.3% | 98.7% | 98.7% | 99.3% |
| top, min-distinct 3 | 8 notes, 1 err | any | 2.9 | 6.2 | 24.0% | 34.7% | 27.7% | 41.0% |
| top, min-distinct 3 | 8 notes, 1 err | exact | 1.3 | 2.3 | 48.7% | 67.0% | 50.7% | 69.7% |
| top, min-distinct 3 | 12 notes, 1 err | any | 9.7 | 22.2 | 89.7% | 95.0% | 93.0% | 96.0% |
| top, min-distinct 3 | 12 notes, 1 err | exact | 3.9 | 8.9 | 95.0% | 97.3% | 96.7% | 97.3% |
| melody, min-distinct 3 | 8 notes, 0 err | any | 19.4 | 48.3 | 84.3% | 97.0% | 95.0% | 99.7% |
| melody, min-distinct 3 | 8 notes, 1 err | any | 3.5 | 8.6 | 27.0% | 39.0% | 29.7% | 42.3% |
| melody, min-distinct 3 | 12 notes, 1 err | any | 14.7 | 28.3 | 85.3% | 96.7% | 89.0% | 97.3% |

**Takeaways**

- **Error-free queries are essentially solved.** Most strict misses are duplicates: 8-note top-line queries go from 78% to 98% top-1 once identical passages in other scores count. Results should collapse identical passages, and the UI could group them as "also appears in…".
- **Wrong notes in short queries are the real gap.** With one wrong note in 8, any-key top-1 is only about 25–35% even with duplicate-aware counting. One wrong note destroys most of the query's interval 3-grams, so candidate generation never surfaces the true score. This is the target of the error-tolerant candidate work.
- **Melody lines are slower than "any line" samples.** p95 for an 8-note error-free query is 26–48 ms, versus 15 ms. Melodic material shares common n-grams, which produces more candidates to verify.

## 7. Conclusions & Recommended Next Steps

1. **The engine comfortably serves 39k real piano scores (24.4M notes) on a laptop CPU:** sub-13 ms p95 for 8–12 note melodies, ~450–1,100 parallel QPS, and ~1.83 GiB steady-state RAM.
2. **Short queries with errors (`6 notes, 1 err`) are inherently information-limited:** a 6-note query has only 3 interval 3-grams, so one wrong note in the interior breaks all 3 grams (even brute force drops to 23.6% top-1 / 50.8% top-10 on 1k). Adding fuzzy/1-mismatch gram lookup or 2-interval grams would improve very short noisy queries.
3. **Cold start is dominated by MusicXML ingestion (25.6 s of 37.4 s):** adding a **persisted binary index** (e.g., `rkyv` or memory-mapped CSR arrays) would drop startup from ~40 s to <1 s and reduce peak build RAM.
4. **Prefilter bitsets for facets:** `Ode to Joy` with `genres: ["classical"]` took 34 ms vs ~10 ms unfiltered because `song_passes` checks every song string on each query. Precomputing per-genre, per-key, and per-time-signature bitsets at catalog build time will make filtered queries as fast as unfiltered ones.
5. **IDF-weighted candidate voting & tie-breaking:** replacing unweighted vote counts with IDF weights (`1 / log(df)`) and a higher `MAX_CANDIDATES` would further eliminate false-positive ties from common melodic motifs on 6-note queries and raise recall closer to brute force.
6. **Memory compactness:** storing `onset`/`dur`/`beat` as `f32` (or quantized integers) would cut `Note` from 32 B to 16–20 B, saving another ~300–400 MiB at 24.4M notes.
7. **Partitioning:** if scaling beyond ~250k scores (150M+ notes), partitioning the inverted index by key signature, time signature, or tempo bucket will keep voting slices cache-resident and bound memory growth.
8. **Empty scores:** 286 of 39,063 imported PDMX files (0.73%) parsed cleanly with 0 usable lines (e.g. <4 pitched notes, percussion-only, or unpitched parts); filtering them out during import or logging them distinctly will tidy catalog stats.
