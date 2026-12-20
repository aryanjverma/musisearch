# 🎵 musisearch

**Search piano sheet music by melody, quickly and accurately.**

Play or type a melody: a single line of notes with whatever rhythm you remember. musisearch finds the piano pieces that contain it and shows you the exact bars of sheet music where it appears.

> **Status:** early development. The engine, API and web app work end to end on a small seed corpus. Building a large public-domain catalog is the next milestone.

## ⚙️ How it works

### 1. Input: a monophonic melody
Enter notes on the on-screen piano or with your computer keyboard. Each note has a pitch and a duration (whole through sixteenth, dotted, and rests). A query is a single moving line with no simultaneous notes, and needs at least 4 notes.

### 2. Two search modes
| Mode | What it matches |
|---|---|
| **Exact key** | The same key you entered, in any octave. You play it in C and it must be in C, but an octave higher or lower is fine. |
| **Any key** | The same melody shape at any transposition. Results report how far the score is shifted from your input (e.g. *+3 semitones*). |

Any-key search doesn't loop over all 12 transpositions. It compares **intervals** (the semitone steps between consecutive notes), which don't change when a melody is moved up or down. Every key is covered in one lookup, and the transposition is recovered from the alignment afterwards.

### 3. Rhythm-aware, tempo-independent
Rhythm is encoded as **ratios between successive note lengths**. Quarter-quarter-half therefore matches eighth-eighth-quarter, but not half-quarter-quarter. Rhythm feeds into ranking rather than acting as a hard filter, so a slightly wrong rhythm still finds the piece.

### 4. Piano scores → searchable lines
Piano music is polyphonic, but queries aren't. Each score is split into monophonic lines, and **every** line is indexed so a melody in the left hand or an inner voice is still found:
- the top line (skyline) of each staff
- the bass line of each staff
- each notated voice

Matches on the main melody line get a small ranking boost.

### 5. Themes as notable moments
musisearch detects each piece's **themes**: melodic passages that repeat. They are shown on each song as its notable moments. A match that lands inside a theme ranks higher, since that is usually the part of a piece people remember.

### 6. Fast, fault-tolerant search, in parallel
1. **Index:** every line is broken into overlapping n-grams. One inverted index holds interval n-grams (for any key) and another holds key-specific n-grams, made of the first note's pitch class plus intervals (for exact key, any octave).
2. **Candidates:** the query's n-grams vote for (line, offset) pairs. Nearby offsets also count, so an extra or missing note doesn't break the match.
3. **Verify:** candidates are aligned to the query with **Smith–Waterman** local alignment, which tolerates wrong notes (with partial credit for near misses), insertions and deletions.
4. **Rank:** pitch similarity, rhythm similarity, theme overlap and the top-line boost are combined into a single 0–1 score.

Parsing, indexing and verification all run in parallel across CPU cores with [rayon](https://github.com/rayon-rs/rayon).

### 7. Filters
Narrow results by **tempo**, **key signature**, **time signature** and **genre**.

## 📂 Project structure
```
musisearch/
├── engine/        # Rust: parsing, indexing, theme detection, search, HTTP API, CLI
├── web/           # React + TypeScript (Vite): melody entry, filters, results with rendered sheet music
├── corpus/        # Searchable scores (MusicXML / MIDI) + <name>.meta.json metadata sidecars
└── docs/DESIGN.md # Full design: data model, algorithms, parameters, API contract
```

## 🚀 Getting started

**Requirements:** [Rust](https://rustup.rs) (stable) and [Node.js](https://nodejs.org) 20+.

### Engine (API server)
```sh
cd engine
cargo run --release --bin musisearch-server -- --corpus ../corpus --port 8080
```
The corpus is parsed and indexed at startup unless a snapshot is provided. For large corpora, build a snapshot once and pass `--index-file` for sub-second restarts:

```sh
cargo run --release --bin musisearch -- --corpus /path/to/corpus build-index --out /path/to/index.msidx
cargo run --release --bin musisearch-server -- --corpus /path/to/corpus --index-file /path/to/index.msidx --port 8080
```

Check `http://localhost:8080/api/health` (`buildMs` reflects load or build time).

#### Deploying the server

Each flag that takes a value has an environment variable, so systemd or Docker can configure the server through env alone. A flag wins over its env variable. Run `musisearch-server --help` for the full list.

| Flag | Env | Default |
|---|---|---|
| `--corpus DIR` | `MUSISEARCH_CORPUS` | `../corpus` |
| `--index-file FILE` | `MUSISEARCH_INDEX_FILE` | none |
| `--host ADDR` | `MUSISEARCH_HOST` | `127.0.0.1` |
| `--port N` | `MUSISEARCH_PORT` | `8080` |
| `--allow-origin ORIGIN` (repeatable; `'*'` = any origin, dev only) | `MUSISEARCH_ALLOWED_ORIGINS` (comma-separated) | `http://localhost:5173,http://127.0.0.1:5173` |
| `--rate-limit N` (search requests/min per IP; GET routes get 10×; `0` disables) | `MUSISEARCH_RATE_LIMIT` | `60` |
| `--trust-proxy` (client IP = left-most `X-Forwarded-For`) | `MUSISEARCH_TRUST_PROXY=1` | off (socket peer) |

Set `--trust-proxy` only behind a reverse proxy such as Caddy that sets `X-Forwarded-For` itself. Without a proxy, clients can forge that header. Fixed limits: a search body may be at most 64 KB (413 otherwise) and hold at most 256 notes and rests (400 otherwise), and each request times out after 10 s (503). Responses are gzip- or brotli-compressed when the client accepts it. The server shuts down gracefully on Ctrl+C or SIGTERM.

### Web app
```sh
cd web
npm install
npm run dev
```
Open [http://localhost:5173](http://localhost:5173). To work on the UI without the engine running, run `npm run dev:mock`. To point it at another server or deploy it as a static site (e.g. Vercel or Cloudflare Pages), see [`web/README.md`](web/README.md).

### CLI
```sh
cd engine
cargo run --release --bin musisearch -- songs
cargo run --release --bin musisearch -- themes <song-id>
# notes are midi:duration (in quarter notes); r = rest
cargo run --release --bin musisearch -- search --mode any --notes "60:1,60:1,67:1,67:1,69:1,69:1,67:2"
# benchmark: samples real passages from the corpus (random key, optional wrong notes) and reports
# latency percentiles, top-1/top-10 recall and parallel throughput for each mode and search path
cargo run --release --bin musisearch -- --corpus ../corpus bench --queries 500 --len 8 --errors 1
```

### Tests
```sh
cd engine && cargo test
cd web && npx vitest run
```

## 🎼 Adding music
Put `.musicxml`, `.xml`, `.mxl` or `.mid` files in `corpus/`, and optionally add a sidecar with metadata:
```json
// corpus/joplin-the-entertainer.meta.json
{ "title": "The Entertainer", "composer": "Scott Joplin", "genres": ["ragtime"] }
```
Key signature, time signature and tempo are read from the score itself. MusicXML is preferred because it carries full notation, so results can render the actual sheet music. MIDI-only pieces are shown as a piano roll.

Good public-domain sources: [PDMX](https://zenodo.org/records/15571083) (MuseScore public-domain scores), [OpenScore](https://github.com/OpenScore) and [Mutopia](https://www.mutopiaproject.org). Check the license of each file you add.

### Using PDMX
Download `PDMX.csv` (~215 MiB) and `mxl.tar.gz` (~1.8 GiB) from [PDMX on Zenodo](https://zenodo.org/records/15571083) into a folder outside the repository (e.g. `pdmx/`), extract `mxl.tar.gz`, and run the built-in importer to keep only deduplicated, no-license-conflict, 1–2 track solo piano scores:

```sh
tar -xzf pdmx/mxl.tar.gz -C pdmx
cd engine
cargo run --release --bin musisearch -- import-pdmx \
  --csv ../pdmx/PDMX.csv \
  --mxl-root ../pdmx/mxl \
  --out ../pdmx-piano-all
cargo run --release --bin musisearch-server -- --corpus ../pdmx-piano-all --port 8080
```

Add `--all-instruments` to keep every instrumentation instead of solo piano (~70k songs; see [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md#10-all-instruments-corpus)). Either way the importer keeps **one arrangement per song**: scores whose melodies overlap heavily (and whose titles match, or whose content is near-identical) are merged, keeping the most popular, and every merge is listed in `<out>/dedup-report.tsv` (`--no-content-dedup` turns this off). Search results can be filtered by instrument family (`solo piano`, `piano`, `voice`, `strings`, `woodwinds`, `brass`, `guitar`, `keyboard`, `percussion`, `other`).

Pass `--limit 1000` (or `10000`) to build a smaller subset. The importer hard-links `.mxl` files when on the same filesystem (falling back to copying) and writes `<stem>.meta.json` sidecars with `title`, `composer`, and lowercase `genres`. Corpus loading walks subdirectories recursively and derives unique, stable song IDs from relative paths when stems collide.

See [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) for scale benchmarks at 1k, 10k, and 39,063 songs (24.4M notes).

> **Attribution:** PDMX — *PDMX: A Large-Scale Public Domain MusicXML Dataset for Symbolic Music Processing*, Phillip Long, Zachary Novack, Julian McAuley, and Taylor Berg-Kirkpatrick (2025), [DOI: 10.5281/zenodo.15571083](https://doi.org/10.5281/zenodo.15571083), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

## 🔌 API
| Endpoint | Description |
|---|---|
| `GET /api/health` | Status and index stats |
| `GET /api/songs?q=&genre=` | List or search songs by title/composer |
| `GET /api/songs/:id` | Song details, including its lines and detected themes |
| `GET /api/songs/:id/file` | Original MusicXML/MIDI file |
| `GET /api/songs/:id/lines/:lineId/notes` | Notes of one line (optionally a measure range) |
| `GET /api/facets` | Available genres, keys, time signatures and tempo range |
| `POST /api/search` | Melody search |

Example request:
```json
POST /api/search
{
  "notes": [{"midi": 60, "duration": 1}, {"midi": 60, "duration": 1},
            {"midi": 67, "duration": 1}, {"midi": 67, "duration": 1}],
  "mode": "any",
  "filters": {"genres": ["children"]},
  "limit": 20
}
```
Each result includes the song, the matched line, the measure span, a score with breakdown, the transposition, any theme it falls in, and the matched notes. See [`docs/DESIGN.md`](docs/DESIGN.md) for the full contract.

## 🌐 Deploying
musisearch can be hosted for free: the web app as a static site on Vercel (or Cloudflare Pages), and the API on an Oracle Cloud Always Free ARM VM behind Caddy for automatic HTTPS. [`docs/DEPLOY.md`](docs/DEPLOY.md) is the step-by-step guide. [`deploy/`](deploy) has a setup script, a systemd unit, a Caddyfile, an env template and a Dockerfile.

## 🗺️ Roadmap
- Large public-domain piano catalog (PDMX piano subset) with a persisted index
- MIDI file upload and humming/singing input (pitch tracking) as query methods
- Genre metadata enrichment
- Partitioning the index by key/time signature/tempo for very large catalogs

## 💻 Technologies
- **Engine:** Rust, rayon, axum, tokio, midly, quick-xml
- **Web:** React, TypeScript, Vite, OpenSheetMusicDisplay, Tone.js

## 📜 License
MIT
