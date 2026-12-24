# musisearch

**Find sheet music by melody.** Hum, type or play a tune with the rhythm you remember, and musisearch finds the scores that contain it, then shows the exact bars where it appears.

**[Try it: musisearch.app](https://musisearch.app)**

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/engine-Rust-b7410e)
![React](https://img.shields.io/badge/web-React%20%2B%20TypeScript-3178c6)

![musisearch: a melody entered on the staff and the matching scores](docs/screenshot.png)

- **~70,000 public-domain scores** from [PDMX](https://zenodo.org/records/15571083): piano, voice, strings, winds, brass, guitar and more, one arrangement per song
- **Hum to search:** hum or sing a tune and it is turned into notes in your browser; the audio never leaves your device
- **Exact or relative match:** find the exact pitches you entered (in any octave), or the same melody starting on any note
- **Forgiving:** tolerates wrong, extra and missing notes, and an approximate rhythm
- **Finds melodies anywhere in a score:** top line, bass line, inner voices and every part of an ensemble
- **Fast:** a median of 36–170 ms per query over 78 million notes, and under 50 ms with an instrument filter ([benchmarks](docs/BENCHMARKS.md))
- **Filters** by instrument, key, time signature, tempo and genre, with results shown as rendered sheet music you can play back

## How it works

1. **Scores become lines.** Each MusicXML/MIDI score is split into monophonic lines: the top line and bass line of each staff, each notated voice, and for ensembles a top line across all instruments. Transposing instruments are stored at concert pitch. Every line is searchable; the main melody gets a small ranking boost.
2. **Lines become n-grams.** Each line is indexed as overlapping **interval** n-grams (pitch steps between notes, so one lookup covers all 12 keys) and **key-specific** n-grams (for exact-match search).
3. **Candidates by voting.** The query's n-grams vote for (line, offset) pairs. Nearby offsets also count, so an extra or missing note doesn't lose the match. Very short or error-prone queries get an extra error-tolerant candidate pass.
4. **Verification.** The best candidates are aligned to the query with **Smith–Waterman** local alignment (partial credit for near-miss notes, gaps for insertions and deletions). Rhythm is compared as **ratios between successive note lengths**, so it's tempo-independent.
5. **Ranking.** Pitch and rhythm similarity, overlap with the piece's detected **themes** (repeated passages, usually the part people remember) and a melody-line boost are combined into one 0–1 score. Repeats of the match within a song are grouped together.

Parsing, indexing and verification run in parallel with [rayon](https://github.com/rayon-rs/rayon). The index is saved as a binary snapshot, so the full 70k-song catalog loads in about 6 seconds. Songs are stored grouped by instrument set, so an instrument filter only scans its slice of the index and runs 4–5× faster. [`docs/DESIGN.md`](docs/DESIGN.md) has the full design and [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) the measurements.

## Getting started

**Requirements:** [Rust](https://rustup.rs) (stable) and [Node.js](https://nodejs.org) 20+.

```sh
# API server on http://localhost:8080, indexing the small sample corpus in corpus/
cd engine
cargo run --release --bin musisearch-server -- --corpus ../corpus

# web app on http://localhost:5173 (in another terminal)
cd web
npm install
npm run dev
```

`npm run dev:mock` runs the web app with built-in fixture data, no server needed. See [`web/README.md`](web/README.md) for configuration.

### The full catalog (PDMX)

Download `PDMX.csv` (~215 MiB) and `mxl.tar.gz` (~1.8 GiB) from [PDMX on Zenodo](https://zenodo.org/records/15571083) into a folder outside the repository, extract the archive, then import and index:

```sh
tar -xzf pdmx/mxl.tar.gz -C pdmx
cd engine
cargo run --release --bin musisearch -- import-pdmx \
  --csv ../pdmx/PDMX.csv --mxl-root ../pdmx/mxl --out ../pdmx-all --all-instruments
cargo run --release --bin musisearch -- --corpus ../pdmx-all build-index --out ../pdmx-all.msidx
cargo run --release --bin musisearch-server -- --corpus ../pdmx-all --index-file ../pdmx-all.msidx
```

The importer keeps scores from PDMX's deduplicated, no-license-conflict subset. It then keeps **one arrangement per song**: scores whose melodies overlap heavily are merged, keeping the most popular, and every merge is listed in `<out>/dedup-report.tsv`. Without `--all-instruments` it keeps solo piano only (~16k songs). `--limit N` builds a small subset.

| Corpus | Songs | Snapshot | Server memory | Index build peak |
|---|---|---|---|---|
| All instruments | ~70k | ~3 GB | ~4.3 GB | ~15 GB |
| Solo piano | ~16k | ~650 MB | ~1 GB | ~3.3 GB |

### Adding your own music

Put `.musicxml`, `.xml`, `.mxl` or `.mid` files in a corpus folder, optionally with a metadata sidecar:

```json
// corpus/joplin-the-entertainer.meta.json
{ "title": "The Entertainer", "composer": "Scott Joplin", "genres": ["ragtime"] }
```

Key, time signature and tempo are read from the score. MusicXML is preferred because results can render the actual sheet music; MIDI-only songs are shown as a piano roll.

## Command line

```sh
cd engine
cargo run --release --bin musisearch -- --corpus ../corpus songs                 # songs and their lines
cargo run --release --bin musisearch -- --corpus ../corpus search --mode any \
  --notes "60:1,60:1,67:1,67:1,69:1,69:1,67:2"                                    # midi:quarters, r = rest
cargo run --release --bin musisearch -- --corpus ../corpus bench --suite          # latency and accuracy
```

Run `musisearch` with no arguments for every command and option.

## API

| Endpoint | Description |
|---|---|
| `GET /api/health` | Status and index stats |
| `GET /api/facets` | Instruments, genres, keys, time signatures and tempo range, with counts |
| `GET /api/songs?q=&genre=&instrument=` | List songs |
| `GET /api/songs/:id` | Song details, lines and themes |
| `GET /api/songs/:id/file` | Original score file |
| `GET /api/songs/:id/lines/:lineId/notes` | Notes of one line, optionally a measure range |
| `POST /api/search` | Melody search |

```json
POST /api/search
{
  "notes": [{"midi": 64, "duration": 1}, {"midi": 64, "duration": 1}, {"midi": 65, "duration": 1},
            {"midi": 67, "duration": 1}, {"midi": 67, "duration": 1}, {"midi": 65, "duration": 1}],
  "mode": "any",
  "filters": {"instruments": ["solo piano"]},
  "limit": 20
}
```

Each result has the song, the matched line and measure span, a score with its breakdown, the transposition, the theme it falls in, the matched notes and the song's other matches. [`docs/DESIGN.md`](docs/DESIGN.md#4-frozen-http-api) has the full contract.

## Project layout

```
engine/            Rust library, API server (musisearch-server) and CLI (musisearch)
  src/ingest/      MusicXML/MXL/MIDI parsing, line splitting, instrument families, PDMX import
  src/search/      candidate voting, alignment, scoring, filters
  src/api/         axum routes, DTOs, rate limiting
web/               React + TypeScript (Vite): staff editor, filters, results with OpenSheetMusicDisplay
corpus/            five sample scores for development
deploy/            setup script, systemd unit, Caddyfile, Dockerfile
docs/              design, benchmarks, deployment and SEO guides
```

## Deploying

The live site runs for free: the web app on Vercel and the API on an Oracle Cloud Always Free VM behind Caddy (automatic HTTPS). [`docs/DEPLOY.md`](docs/DEPLOY.md) is the step-by-step guide, including every server flag and environment variable. See [`docs/SEO.md`](docs/SEO.md) for search-engine metadata, Lighthouse results, and the Search Console checklist.

## Contributing

Issues and pull requests are welcome. Before sending a change:

```sh
cd engine && cargo test && cargo clippy --all-targets && cargo fmt --check
cd web && npm test && npm run lint && npm run build
```

Ideas: MIDI file upload, more score sources (OpenScore, Mutopia), and a lighter index for smaller servers.

## Acknowledgements

Scores come from **PDMX**: Phillip Long, Zachary Novack, Julian McAuley and Taylor Berg-Kirkpatrick, *PDMX: A Large-Scale Public Domain MusicXML Dataset for Symbolic Music Processing* ([arXiv:2409.10831](https://arxiv.org/abs/2409.10831), [doi:10.5281/zenodo.15571083](https://doi.org/10.5281/zenodo.15571083)), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). musisearch only serves scores from PDMX's public-domain/CC0 subset.

## License

[MIT](LICENSE)
