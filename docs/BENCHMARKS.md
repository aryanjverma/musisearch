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

## Accuracy work

Implementation: `841f4e4`, branch `aryanjverma/ms-accuracy`. Baseline searches
use the search module from `cad22d2`; both binaries use the same benchmark CLI
(including the short-line duplicate-check fix in `b53e7e7`). All rows below
use 500 queries, seed 42, index path, `--no-brute --no-par`. Main suites sample
`--source any --min-distinct 1`; percentages are strict source-song recall.
The v1 full-corpus A/B processes load an identical snapshot copied to a temporary
file, preserving the read-only corpus and its original catalog ordering.

The final algorithm adds a bounded fallback for queries of at most eight notes
whose retained diagonals do not cover all query grams exactly. It corrects one
note per four-note gram by +/-1 or +/-2 semitones, including both adjacent
intervals for interior notes. Exact keys receive twice the posting-rarity weight
of corrected keys; each query gram position contributes once per diagonal.
Ties prefer top lines. The original 300 candidates remain, with at most 900
additional candidates, 400,000 extra postings, and a 50,000-posting per-list cap.
No index/model layouts, verification scores, or HTTP contracts change. Queries
longer than eight notes keep the original retrieval and verification path.

An unconditional 80,000-posting / 600-candidate prototype reduced six-note
error-free top-1 by 0.8 percentage points on 10k and was rejected. The final
support gate preserves strong exact candidates and avoids unnecessary fallback.
Fuzzy recovery still spends additional bounded work on difficult short queries;
the tables expose that tail-latency cost rather than treating it as free recall.

### v1 `pdmx-piano-10k`

| Notes | Errors | Mode | Before top-1 / top-10 | After top-1 / top-10 | Before p50 / p95 ms | After p50 / p95 ms |
|---:|---:|---|---:|---:|---:|---:|
| 6 | 0 | any | 44.4% / 69.6% | 45.0% / 71.6% | 5.136 / 29.934 | 2.586 / 54.732 |
| 6 | 0 | exact | 67.0% / 85.8% | 68.8% / 89.8% | 2.385 / 6.724 | 1.353 / 10.772 |
| 6 | 1 | any | 4.2% / 7.8% | 10.4% / 19.8% | 3.494 / 9.558 | 2.990 / 23.727 |
| 6 | 1 | exact | 10.6% / 22.4% | 16.4% / 39.4% | 1.202 / 5.457 | 2.683 / 8.512 |
| 8 | 0 | any | 77.2% / 91.0% | 77.6% / 92.0% | 6.203 / 16.391 | 3.682 / 49.809 |
| 8 | 0 | exact | 84.6% / 91.2% | 88.6% / 97.0% | 3.300 / 8.609 | 1.665 / 19.340 |
| 8 | 1 | any | 28.4% / 39.6% | 36.8% / 60.8% | 4.695 / 11.351 | 22.938 / 50.624 |
| 8 | 1 | exact | 46.4% / 65.6% | 55.0% / 84.2% | 1.927 / 5.594 | 6.439 / 17.382 |
| 12 | 0 | any | 92.6% / 97.2% | 92.6% / 97.2% | 9.100 / 18.855 | 5.513 / 10.918 |
| 12 | 0 | exact | 93.8% / 96.4% | 93.8% / 96.4% | 4.189 / 12.628 | 2.744 / 7.910 |
| 12 | 1 | any | 82.6% / 92.6% | 82.6% / 92.6% | 7.140 / 14.270 | 5.177 / 9.577 |
| 12 | 1 | exact | 89.0% / 93.8% | 89.0% / 93.8% | 3.258 / 8.581 | 2.006 / 5.284 |

Host load varied during these measurements. In particular, unchanged 12-note
searches became faster as concurrent compilation ended; this is not an algorithmic
speedup. Repeated full-corpus A/B ratios below assess the protected latency budget.

### v1 `pdmx-piano-all`

| Notes | Errors | Mode | Before top-1 / top-10 | After top-1 / top-10 | Before p50 / p95 ms | After p50 / p95 ms |
|---:|---:|---|---:|---:|---:|---:|
| 6 | 0 | any | 31.8% / 56.4% | 32.4% / 57.6% | 3.616 / 96.189 | 3.687 / 134.429 |
| 6 | 0 | exact | 52.0% / 78.6% | 52.2% / 80.6% | 1.401 / 8.535 | 1.395 / 17.180 |
| 6 | 1 | any | 1.8% / 3.6% | 5.2% / 11.6% | 2.297 / 11.846 | 3.605 / 39.996 |
| 6 | 1 | exact | 4.4% / 11.8% | 7.6% / 24.6% | 1.144 / 2.436 | 1.931 / 12.927 |
| 8 | 0 | any | 68.4% / 86.0% | 69.6% / 87.0% | 4.974 / 16.459 | 8.080 / 66.440 |
| 8 | 0 | exact | 81.6% / 91.4% | 83.6% / 94.2% | 2.013 / 5.794 | 1.989 / 34.778 |
| 8 | 1 | any | 15.8% / 26.2% | 24.0% / 45.0% | 4.298 / 12.485 | 41.718 / 55.534 |
| 8 | 1 | exact | 30.2% / 51.6% | 39.4% / 72.6% | 1.542 / 3.227 | 12.461 / 26.722 |
| 12 | 0 | any | 89.4% / 96.6% | 89.4% / 96.6% | 11.420 / 27.040 | 9.320 / 19.743 |
| 12 | 0 | exact | 92.2% / 97.2% | 92.2% / 97.2% | 3.664 / 11.765 | 3.002 / 7.069 |
| 12 | 1 | any | 72.8% / 86.4% | 72.8% / 86.4% | 7.697 / 18.315 | 7.686 / 17.588 |
| 12 | 1 | exact | 86.6% / 94.2% | 86.6% / 94.2% | 2.533 / 5.494 | 2.529 / 5.528 |

Strict and duplicate-aware error-free recall are non-regressing in every case
on both corpora. Noisy six-note any-key top-10 improves 3.2x at full scale;
noisy eight-note any-key top-10 gains 18.8 percentage points.

### Repeated latency check

The full v1 processes ran A, B, A, B sequentially. The first pair ran the full
suite; the second repeated the budget case: 12 notes, no errors, any-key mode.

| Pair | Baseline p95 ms | Candidate p95 ms | Candidate / baseline | Candidate max ms |
|---|---:|---:|---:|---:|
| A1 / B1 | 27.040 | 19.743 | 0.73x | 166.598 |
| A2 / B2 | 19.022 | 19.883 | 1.05x | 148.485 |

Both candidate p95 measurements satisfy the 25 ms requirement directly. The
conservative repeated ratio, applied to the documented 12.3 ms baseline as
requested for the shared-load run, is approximately 12.9 ms. This protects the
long-query budget; it does not imply that short-query fuzzy retrieval is free.

### Top-line queries with at least three distinct pitches

These cases use `--source top --min-distinct 3 --errors 1`, 500 queries and
seed 42. Each recall cell is top-1 / top-10. Equivalent recall uses the CLI's
`top1~` / `top10~` columns, which also accept identical melodies in other scores.

| Corpus | Notes | Mode | Strict before -> after | Equivalent before -> after | p95 ms before -> after |
|---|---:|---|---:|---:|---:|
| v1 10k | 8 | any | 25.4% / 35.4% -> 46.4% / 67.6% | 29.2% / 41.8% -> 50.4% / 71.6% | 8.517 -> 47.106 |
| v1 10k | 8 | exact | 48.8% / 66.4% -> 62.6% / 88.2% | 51.0% / 68.4% -> 65.4% / 89.8% | 2.842 -> 16.723 |
| v1 10k | 12 | any | 88.2% / 95.4% -> 88.2% / 95.4% | 91.2% / 96.2% -> 91.2% / 96.2% | 20.423 -> 16.868 |
| v1 10k | 12 | exact | 94.6% / 97.6% -> 94.6% / 97.6% | 96.4% / 97.6% -> 96.4% / 97.6% | 7.390 -> 5.358 |
| v1 all | 8 | any | 11.0% / 17.0% -> 24.4% / 40.8% | 14.8% / 23.4% -> 30.4% / 45.4% | 10.112 -> 54.480 |
| v1 all | 8 | exact | 25.6% / 41.6% -> 43.0% / 74.2% | 30.2% / 46.2% -> 50.6% / 78.6% | 3.483 -> 28.846 |
| v1 all | 12 | any | 72.8% / 86.6% -> 72.8% / 86.6% | 81.2% / 87.6% -> 81.2% / 87.6% | 16.904 -> 17.009 |
| v1 all | 12 | exact | 87.2% / 96.6% -> 87.2% / 96.6% | 93.6% / 96.8% -> 93.6% / 96.8% | 5.606 -> 5.654 |

### Optional cleaner corpus: `pdmx-piano-v2-all`

The v2 corpus contains 16,105 songs, 98,351 lines and 17,220,357 notes. The same
500-query, seed-42 suite gives the following results. A temporary snapshot is
built once and reused, leaving the corpus read-only. Error-free recall is also
non-regressing in all measured v2 cases.

| Notes | Errors | Mode | Before top-1 / top-10 | After top-1 / top-10 | Before p50 / p95 ms | After p50 / p95 ms |
|---:|---:|---|---:|---:|---:|---:|
| 6 | 0 | any | 44.8% / 69.4% | 44.8% / 70.0% | 3.604 / 81.188 | 2.683 / 108.566 |
| 6 | 0 | exact | 67.2% / 84.6% | 68.4% / 88.2% | 1.355 / 8.035 | 1.208 / 18.785 |
| 6 | 1 | any | 1.8% / 5.0% | 6.2% / 14.8% | 2.275 / 10.278 | 3.750 / 42.676 |
| 6 | 1 | exact | 5.6% / 17.0% | 9.4% / 30.2% | 1.168 / 3.304 | 2.474 / 9.748 |
| 8 | 0 | any | 74.8% / 87.2% | 76.4% / 88.6% | 5.421 / 13.917 | 5.481 / 57.584 |
| 8 | 0 | exact | 83.6% / 89.0% | 87.6% / 94.4% | 1.906 / 9.289 | 1.649 / 25.665 |
| 8 | 1 | any | 19.2% / 29.6% | 31.2% / 50.8% | 4.282 / 10.133 | 34.197 / 51.764 |
| 8 | 1 | exact | 36.8% / 54.6% | 46.6% / 76.4% | 1.565 / 6.146 | 8.319 / 22.786 |
| 12 | 0 | any | 91.8% / 96.6% | 91.8% / 96.6% | 8.443 / 15.766 | 7.519 / 15.425 |
| 12 | 0 | exact | 92.4% / 95.6% | 92.4% / 95.6% | 3.037 / 12.271 | 2.399 / 11.489 |
| 12 | 1 | any | 76.2% / 87.2% | 76.2% / 87.2% | 8.388 / 15.730 | 7.094 / 15.219 |
| 12 | 1 | exact | 86.6% / 92.6% | 86.6% / 92.6% | 2.650 / 9.907 | 2.295 / 9.437 |

The corresponding `--source top --min-distinct 3 --errors 1` cases are:

| Notes | Mode | Strict before -> after | Equivalent before -> after | p95 ms before -> after |
|---:|---|---:|---:|---:|
| 8 | any | 19.6% / 28.4% -> 37.6% / 56.2% | 22.4% / 33.4% -> 41.6% / 59.4% | 8.515 -> 49.775 |
| 8 | exact | 42.4% / 55.8% -> 61.8% / 86.4% | 44.6% / 58.6% -> 64.2% / 88.2% | 2.400 -> 21.215 |
| 12 | any | 88.0% / 94.4% -> 88.0% / 94.4% | 91.2% / 94.8% -> 91.2% / 94.8% | 14.135 -> 14.275 |
| 12 | exact | 93.4% / 96.4% -> 93.4% / 96.4% | 95.8% / 96.4% -> 95.8% / 96.4% | 4.731 -> 4.894 |

### Correctness and latency diagnostics

After merging the parser, snapshot and CLI fixes, `cargo test` passes 78 tests
with two intentionally ignored tests, and `cargo clippy --all-targets` is clean.
New tests cover an interior wrong note that destroys every exact gram in both
modes, transposition, filtering, duplicate suppression, the posting-list and
candidate caps, and the complete-query fast path.

The ignored external scale regression can be run with:

```powershell
cargo test --release repeated_noisy_query_has_bounded_scale_latency -- --ignored --nocapture
```

It repeats a captured noisy eight-note query 20 times on the 10k corpus, asserts
the 1,200-window bound and a 200 ms maximum, and passed with a 53.397 ms maximum.
Set `MUSISEARCH_SCALE_CORPUS` to override its corpus path. The final full v1 suite
has a maximum of 192.881 ms across all candidate queries; its repeated 12-note
budget checks peak at 166.598 and 148.485 ms.

An earlier 40-minute wall-time sample coincided with a 40m37s release-build
pause despite only about 25 seconds of compiler CPU time, consistent with host suspension.
It occurred on the unchanged 12-note path, which verifies at most 89,100 alignment
cells. An additional 1.205-second loaded-run outlier supplied the captured
eight-note regression above. Both are recorded rather than attributed to an
unbounded search loop; final repeated measurements stayed below 200 ms. Searches
over one second now log their complete request, options and candidate count.

The initial full run also exposed a benchmark-only duplicate-check panic on
matched lines shorter than the query. `b53e7e7` fixes it; the full v1 suite and
both top-line cases were rebuilt and rerun with the fix before recording the
tables above.

## 9. Final merged build — `pdmx-piano-v2-all`, quiet machine

Branch `rust-rewrite` at the merge of all four workstreams:

- strict piano filter (v2 corpus)
- binary snapshots
- error-tolerant short-query retrieval
- realistic bench

All runs are on a quiet machine with no other agents or builds running: Intel Core Ultra 7 258V, 8 threads, 32 GB RAM, release build. Each run is 500 queries, seed 42, index path, and `qps` is measured with queries run in parallel.

**Corpus and startup**

- Corpus: 16,105 songs, 98,351 lines, 17.2M notes, 0 parse failures.
- Cold build: 20.4 s, peak 3.3 GB.
- Snapshot load (`--index-file`): **4.0 s**, 919 MB working set, peak 1.6 GB. The snapshot file is 649 MB.

### Realistic queries: `--source top --min-distinct 3`

| Query | Mode | p50 ms | p95 ms | p99 ms | top-1 | top-10 | top-1~ | top-10~ | QPS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 6 notes, 0 err | any | 2.8 | 40.2 | 84.8 | 54.0% | 74.8% | 98.2% | 99.4% | 1094 |
| 6 notes, 0 err | exact | 1.2 | 2.3 | 19.0 | 74.6% | 93.8% | 99.4% | 100.0% | 4004 |
| 6 notes, 1 err | any | 2.9 | 35.3 | 55.4 | 6.2% | 12.4% | 8.2% | 18.0% | 943 |
| 6 notes, 1 err | exact | 2.1 | 9.7 | 13.9 | 13.2% | 30.2% | 15.8% | 35.0% | 2312 |
| 8 notes, 0 err | any | 5.4 | 57.8 | 67.4 | 81.4% | 95.6% | 97.2% | 99.2% | 528 |
| 8 notes, 0 err | exact | 1.8 | 22.5 | 31.6 | 90.4% | 98.4% | 99.2% | 99.8% | 2166 |
| 8 notes, 1 err | any | 40.4 | 59.0 | 67.8 | 37.6% | 56.2% | 41.6% | 59.4% | 222 |
| 8 notes, 1 err | exact | 9.3 | 22.8 | 29.4 | 61.8% | 86.4% | 64.2% | 88.2% | 796 |
| 12 notes, 0 err | any | 9.2 | 17.6 | 21.7 | 93.6% | 98.4% | 99.2% | 99.6% | 849 |
| 12 notes, 0 err | exact | 2.7 | 5.8 | 12.1 | 95.6% | 99.0% | 99.2% | 99.2% | 2578 |
| 12 notes, 1 err | any | 7.2 | 14.6 | 18.9 | 88.0% | 94.4% | 91.2% | 94.8% | 1027 |
| 12 notes, 1 err | exact | 2.5 | 5.0 | 8.8 | 93.4% | 96.4% | 95.8% | 96.4% | 2929 |

### Harsh queries: `--source any` (every line, including bass and accompaniment)

| Query | Mode | p50 ms | p95 ms | p99 ms | top-1 | top-10 | top-1~ | top-10~ | QPS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 6 notes, 0 err | any | 2.6 | 110.8 | 125.1 | 44.8% | 70.0% | 95.2% | 98.8% | 488 |
| 6 notes, 1 err | any | 3.6 | 50.3 | 91.0 | 6.2% | 14.8% | 9.6% | 22.6% | 757 |
| 8 notes, 0 err | any | 5.4 | 62.3 | 121.0 | 76.4% | 88.6% | 95.2% | 98.8% | 415 |
| 8 notes, 1 err | any | 36.5 | 60.3 | 69.6 | 31.2% | 50.8% | 34.2% | 55.4% | 247 |
| 12 notes, 0 err | any | 7.5 | 15.9 | 20.4 | 91.8% | 96.6% | 96.4% | 99.0% | 920 |
| 12 notes, 1 err | any | 7.0 | 15.1 | 18.5 | 76.2% | 87.2% | 79.4% | 89.0% | 1042 |

### Takeaways

- **Error-free queries of 8+ notes are effectively solved.** At least 97% of the time the right melody comes back first (counting identical passages in other scores, `~`).
- **Short queries with errors improved, but remain the frontier.** For 8 notes with 1 error in any key, top-1 rose from about 24% to 37.6% on 10k-scale top-line queries. That improvement costs about 40 ms at p50, because the error-tolerant candidate path does more work.
- **6 notes with 1 error stays hard.** It has too little information to separate one wrong note from a different melody in a 17M-note corpus. The UI should nudge users toward 8 or more notes.
- **Two-thirds of the strict misses on 6-note queries are duplicates.** Next steps:
  - collapse identical passages in results, shown as "also appears in N scores"
  - IDF-weighted (rarity-weighted) re-ranking
  - an mmap/zero-copy snapshot to cut the 4 s load

## 10. All-instruments corpus

`import-pdmx --all-instruments` over the full PDMX (254,077 rows): 31,221 dropped for license conflicts, 145,502 outside PDMX's deduplicated subset, 6,828 merged as another arrangement of the same song (melody fingerprint + title, most popular kept; 5,472 with matching titles, 1,356 near-identical content under different titles), 603 with no usable lines, 33 missing paths. **69,890 songs kept** (1.2 GB corpus, import ~4.6 min).

| | Solo piano v2 | All instruments |
|---|---|---|
| Songs / lines / notes | 16,105 / 98,550 / 17.3M | 69,890 / 382,353 / 78.2M |
| Snapshot | 652 MB | 2.95 GB |
| Snapshot load: working set / peak | 0.9 GB / 1.7 GB | 4.1 GB / 7.3 GB |
| `build-index` peak | 3.3 GB | 14.7 GB (~9.5 min) |

Instrument facets: piano 27,227 · solo piano 18,161 · voice 16,516 · woodwinds 11,063 · strings 7,295 · brass 6,880 · keyboard 4,267 · guitar 4,136 · percussion (pitched) 2,552 · other 19,225 (mostly unnamed single-staff folk tunes).

Candidate limits (`MAX_GRAM_POSTINGS`, `MAX_CANDIDATES`, the short-query budgets) now scale linearly with index postings relative to 17M (the solo-piano index, so it is unchanged). Bench: 500 queries, seed 42, `--source top --min-distinct 3 --no-brute`, laptop (8 threads); top-1 / top-10 / top-1~ (identical melody first) / p50 / p95 ms:

| Corpus, query | any key | exact key |
|---|---|---|
| Piano, 8 notes, 0 errors | 78.8 / 95.8 / 97.6 · 5 / 50 | 89.8 / 98.0 / 99.2 · 2 / 19 |
| Piano, 8 notes, 1 error | 37.8 / 56.6 / 41.8 · 39 / 54 | 61.8 / 86.2 / 63.8 · 9 / 21 |
| Piano, 12 notes, 1 error | 87.6 / 94.4 / 90.8 · 7 / 15 | 93.2 / 96.4 / 95.8 · 2 / 5 |
| All, 8 notes, 0 errors | 68.0 / 87.8 / 95.0 · 33 / 276 | 83.6 / 96.6 / 98.0 · 9 / 122 |
| All, 8 notes, 1 error | 24.4 / 39.6 / 28.0 · 165 / 278 | 41.0 / 63.8 / 43.8 · 43 / 116 |
| All, 12 notes, 1 error | 76.4 / 88.8 / 81.6 · 39 / 86 | 86.0 / 95.0 / 90.2 · 12 / 26 |

Without scaling, the all-instruments any-key numbers were 61.2 (8/0), 16.2 (8/1) and 52.4 (12/1) top-1; sqrt scaling gave 66.2 / 20.4 / 67.8 at about half the latency. The piano rows match the pre-change baseline within noise (the new ensemble line splitting only changes multi-part scores). 8-note any-key queries are inherently ambiguous at this size: top-1~ shows the exact melody is found, but other songs share it.

### Instrument-filtered search

Songs are stored grouped by instrument set (solo piano first), so each set owns a contiguous block of line ids and every (line-sorted) posting list is ordered the same way. An instrument filter becomes a handful of line ranges: posting lists are sliced with binary search instead of scanned through a mask, and the candidate limits are sized to the filtered postings. Other filters (tempo, key, time signature, genre) still use a per-line mask and full-size limits. No extra memory; the snapshot only has to be rebuilt once for the new order.

Same bench (500 queries, seed 42, `--source top --min-distinct 3 --no-brute`), queries sampled from songs with the instrument and searched with `--instrument`; top-1 / top-10 · p50 / p95 ms:

| All instruments corpus, query | no filter, any | `solo piano`, any | `solo piano`, exact | `strings`, any | `strings`, exact |
|---|---|---|---|---|---|
| 8 notes, 0 errors | 68.0 / 89.2 · 36 / 290 | 83.0 / 95.6 · 7 / 67 | 92.2 / 99.6 · 2 / 13 | 79.4 / 91.2 · 8 / 74 | 90.0 / 99.0 · 2 / 23 |
| 8 notes, 1 error | 21.6 / 37.0 · 171 / 280 | 34.6 / 51.0 · 47 / 73 | 56.4 / 82.2 · 13 / 28 | 33.4 / 50.8 · 47 / 77 | 58.8 / 83.4 · 14 / 33 |
| 12 notes, 1 error | 75.0 / 90.6 · 41 / 91 | 87.4 / 94.6 · 9 / 20 | 92.0 / 95.0 · 3 / 6 | 78.6 / 88.2 · 10 / 22 | 89.4 / 96.0 · 3 / 6 |

A `solo piano` search on the 70k-song corpus is as fast and accurate as the old 16k solo-piano corpus (12 notes / 1 error: 87.4% vs 87.6% top-1). Unfiltered numbers differ slightly from the table above only because the new song order changes which queries are sampled.

