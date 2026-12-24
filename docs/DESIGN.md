# musisearch — design

Goal: search piano sheet music quickly and accurately by a user-entered **monophonic** melody (varying pitches and rhythms, no simultaneous notes).

## Decisions

- **Catalog:** public-domain MusicXML (`.musicxml`, `.xml`, `.mxl`) plus MIDI, in `corpus/`. Each file can have an optional sidecar `corpus/<stem>.meta.json` holding `{"title","composer","genres":[]}`.
- **Backend:** Rust (`engine/`), using midly, quick-xml + zip, axum 0.8, tokio, tower-http 0.7 (cors), rayon and serde. Indexing and search run in parallel on rayon. Search work goes through `spawn_blocking`.
- **Polyphony:** every score is split into monophonic lines: a skyline and a bass per staff, and one line per MusicXML voice. For MIDI it is a skyline and a bass per track. All lines are indexed, and matches on the top line get a ranking boost.
- **Index:** a full interval n-gram inverted index, so nothing is missed, plus a key-specific (pitch class + interval) n-gram index for exact-key mode. Themes are repeated passages found in each song. They boost a match's ranking and are shown as "notable moments".
- **Modes:** `exact` requires the same key, meaning the same pitch classes in any octave, so the transposition must be a multiple of 12 (enharmonic spellings count as equal). `any` matches by intervals and reports the transposition.
- **Rhythm:** tempo-invariant, using quantized log2 ratios between inter-onset intervals. It is used for scoring only, never as a hard filter. Small pitch and rhythm errors are tolerated through n-gram voting followed by Smith–Waterman verification.
- **Filters:** tempo range, key signature, time signature and genre.
- **Persistence:** optional binary snapshot (`.msidx`) built with `musisearch build-index` or on first server start when `--index-file` is set. Load skips corpus parsing when the snapshot header (format version, engine version, build parameters) and corpus fingerprint (file count, total bytes, max mtime) match.

## 1. Layout

```
corpus/   *.mid, *.musicxml/*.xml/*.mxl, <stem>.meta.json
engine/   Cargo.toml   (lib musisearch_engine; bins musisearch-server, musisearch)
  src/lib.rs
  src/config.rs        all tuning constants
  src/model.rs         Note, Line, LineKind, Song, SongMeta, KeySig, TimeSig, Theme, Span
  src/ingest/mod.rs    load_corpus(dir)->Vec<Song> (rayon over files; bad file logged+skipped)
  src/ingest/musicxml.rs  parse_musicxml(bytes)->Result<ParsedScore> (quick-xml streaming)
  src/ingest/mxl.rs    read_mxl(bytes)->Vec<u8> (META-INF/container.xml -> rootfile)
  src/ingest/midi.rs   parse_midi(bytes)->Result<ParsedScore> (midly)
  src/ingest/meta.rs   sidecar loading; fallback title = file stem
  src/ingest/lines.rs  split_lines(&ParsedScore)->Vec<Line> (skyline/bass/voice, dedup)
  src/features.rs      intervals(), rhythm_buckets()
  src/index.rs         NgramIndex, AbsIndex, key packing
  src/themes.rs        detect_themes(&Song)->Vec<Theme>
  src/catalog.rs       Catalog{songs,lines,interval_idx,abs_idx,facets}; Catalog::build(dir); Catalog::load_or_build
  src/persist.rs       SnapshotHeader, corpus fingerprint, read_snapshot/write_snapshot, SnapshotStore trait
  src/search/{mod,filters,candidates,align,score}.rs
  src/api/{types,routes}.rs   serde DTOs (rename_all="camelCase"); router(Arc<Catalog>)
  src/bin/server.rs    --corpus ../corpus --port 8080 (env MUSISEARCH_*; see --help)
  src/bin/cli.rs       index | songs | themes <id> | search --mode any --notes "60:1,62:0.5,r:1,64:1" [--genre x]
  tests/{ingest,search,api}.rs
web/      Vite + React + TS
```

## 2. Data model

```rust
struct Note { pitch:u8, onset:f64 /*quarters from start*/, dur:f64, measure:u32 /*1-based ordinal*/, beat:f64 /*quarters into measure*/ }
enum LineKind { Skyline, Bass, Voice }
struct Line { id:u32, song:u32, kind:LineKind, part:Option<String>, staff:Option<u8>, voice:Option<String>,
              track:Option<u16>, is_top:bool, notes:Vec<Note>, ivals:Vec<i8>, rhythm:Vec<i8> }
struct Song { idx:u32, id:String /*slug of stem*/, meta:SongMeta, format:Format, path:PathBuf,
              key:Option<KeySig>, time_sig:Option<TimeSig>, tempo:Option<f32>, measure_count:u32,
              measure_labels:Vec<String>, lines:Vec<u32>, themes:Vec<Theme> }
struct Theme { id:u32, len:u32, occurrences:Vec<(u32 /*line*/, u32 /*start*/, u32 /*end*/)> }
struct Posting { line:u32, pos:u32 }   // CSR layout: postings: Vec<Posting>, offsets: FxHashMap<u32, (u32, u32)>
```

### Parsing rules

- Tied notes are merged into one note. Grace notes are dropped. Repeats are not unfolded.
- `<backup>` and `<forward>` move the time cursor. A note marked `<chord>` reuses the previous note's onset.
- Tempo comes from the first `sound@tempo`, falling back to `metronome`, then to None. Key and time signature are taken from their first occurrence.
- MIDI: skip channel 10. Pair each note-on with its note-off. Onsets and durations are snapped to a 1/24-quarter grid to absorb humanized timing. Measures come from time-signature events plus ticks per quarter. Format-0 files are split by channel.

### Lines

- **Skyline:** group a staff's or track's notes by onset and keep the highest.
- **Bass:** the same grouping, keeping the lowest.
- **Voice:** one line per (part, voice), keeping the top note of each chord.
- **Cross-staff skyline:** for a multi-staff MusicXML part, one extra skyline over all its staves (`staff: null`), so melodies that move between hands (e.g. the Bach prelude arpeggio) are searchable.
- Lines with identical (pitch, onset) sequences are merged, and the skyline wins. Between a voice line and a bass line the voice wins. Lines with fewer than 4 notes are dropped.
- `is_top` marks the skyline of the first part's staff 1. For MIDI it marks the skyline of the track with the highest mean pitch.

### Features

- **Interval:** `ival[i] = p[i+1]-p[i]`, clamped to ±31.
- **Rhythm:** take `ioi[i] = onset[i+1]-onset[i]`, using the note's duration for the last note. Then `rhythm[i] = clamp(round(2*log2(ioi[i]/ioi[i-1])), -4, 4)`, with `rhythm[0] = 0`.

## 3. Algorithms

### Query

- A rest (`midi:null`) adds its duration to the previous note's inter-onset interval. A leading rest is ignored.
- A query needs at least 4 pitched notes (otherwise the response is 400 `query_too_short`) and at most 64.

### Index keys

- **Interval 3-gram (4 notes):** `Σ (ival+32) << 6k`.
- **Exact-key 4-gram:** `(p0 % 12) | (ival_key(3 intervals) << 4)`. It is key-specific but octave-invariant.
- Every position of every line is indexed.

### Prefilter

- **Tempo:** `[min,max]` inclusive. A song with unknown tempo is excluded only when a tempo filter is set.
- **Keys:** fifths must be equal, and mode must be equal if it is given.
- **Time signatures:** exact match.
- **Genres:** any overlap, case-insensitive.

### Candidates

- For each query gram at position `qpos`, every posting votes for `(line, diag=pos-qpos)`. Votes at `diag±1` and `diag±2` also count toward it.
- **High-frequency gram pruning:** active query grams are sorted ascending by posting-list length. Grams exceeding `MAX_GRAM_POSTINGS = 100_000` (e.g. repeated notes `[0, 0, 0]`) are skipped as long as at least `MIN_ACTIVE_GRAMS = 3` rarer grams remain.
- Voting packs `(line, diag)` into a `u64`, sorts, run-length encodes, smooths with a two-pointer sliding window across `±DIAG_SPREAD`, suppresses overlapping diagonals per line, and keeps the top 300 pairs in a bounded min-heap.
- **Brute-force fallback:** if the filtered lines hold at most 500k notes in total, or the query has fewer than 2 grams, align every filtered line in parallel. Tests use `SearchOptions{force_index:true}` to exercise the index path.
- The window is `line[diag-8 .. diag+qlen+8]`. Pairs on the same line within max(qlen/2, 2) of a better diagonal are suppressed; ties prefer more votes on the exact diagonal.
- Brute force aligns whole lines and may return up to `maxPerSong` non-overlapping alignments per line.
- When no filters are set, candidate generation and brute-force note counting skip building the per-song/per-line allow mask.

### Short-query error-tolerant candidates

For index searches of 4–8 notes (`SHORT_QUERY_NOTES = 8`), a bounded second
retrieval pass supplements the original 300 candidates when none of their
diagonals has exact support from every query gram. A completely supported
diagonal keeps the original fast path and ranking. For every four-note
window, it looks up the original key and keys obtained by correcting each note
by -2, -1, +1 or +2 semitones. Changing an interior note updates both adjacent
intervals; exact-key variants also update the first pitch class when needed.
Keys use the existing indexes, so this requires no additional persistent index.

The supplement skips lists exceeding `SHORT_MAX_LIST = 50_000` postings and
visits the remaining lists rarest first, stopping before their cumulative length
exceeds `SHORT_POSTINGS_BUDGET = 400_000`. A gram's integer rarity weight is
`clamp(floor(4 * ln(total_index_postings / list_length)), 1, 63)`; original
keys receive twice that weight. Posting frequency is a cheap rarity proxy,
rather than a count of distinct lines. At each `(line, diagonal)`, each query
gram position contributes its maximum weight once. This avoids rewarding many
variants of the same gram, or smoothing repeated motifs into inflated support.

A bounded heap retains `SHORT_CANDIDATES = 900` additional pairs, breaking
equal-weight ties in favor of top lines, then lower line and diagonal IDs for
determinism. Pairs within `query_note_count / 2` of a retained diagonal on the
same line are suppressed. Original candidates are retained, so at most 1,200
windows are verified. Filters apply to both passes. Verification and final
scoring are unchanged; queries longer than eight notes follow the original
path, protecting the common 12-note latency budget. This is bounded approximate
retrieval, not a guarantee of finding every single-note error.

The index path verifies at most 300 windows normally or 1,200 with the short
fallback; each contains at most `query_note_count + 2 * WINDOW_PAD` notes.
Thus a 12-note query has at most `300 * 11 * 27 = 89,100` alignment cells,
and an eight-note fallback has at most `1,200 * 7 * 23 = 193,200` cells.
Searches exceeding one second emit a warning with the complete request,
options, candidate count and elapsed time for reproducible diagnosis.

### Verification

Smith–Waterman over intervals. The substitution score uses `d = |qi-si|`:

| d | Score |
|---|---|
| 0 | +2.0 |
| 1 | +1.0 |
| 2, same sign | 0.0 |
| otherwise | -1.0 |

- Gaps are affine: open -1.5, extend -0.5.
- `pitchScore = clamp(best/(2.0*(m-1)),0,1)`.
- `transposition = median(scorePitch - queryPitch)` over aligned notes.
- In exact mode, any hit with `transposition % 12 != 0` is discarded. Octave shifts are allowed and reported (e.g. -12).

### Rhythm score

`mean over aligned pairs of max(0, 1-|bq-bs|/2)`. A query with no rhythm information scores 0.5. The pair for query note 0 is skipped (its bucket is 0 by definition). "No rhythm information" means a pitched note has a non-positive or non-finite duration.

### Themes

Computed per song over its skyline and voice lines.

1. Hash every interval 6-gram (7 notes). Skip grams with fewer than 2 distinct intervals, and skip all-zero grams.
2. A gram with at least 2 non-overlapping occurrences seeds a theme. Overlap is measured in time (onsets), so the same passage on two lines is not a repeat.
3. Extend each seed into a maximal repeat.
4. Merge occurrences that overlap by at least 50%. A theme must be at least 7 notes long.
5. Rank themes by `occurrences*len` and keep the top 8.

For each hit, `themeOverlap` is the fraction of aligned notes that fall inside a theme occurrence.

### Score

```
base  = 0.75*pitchScore + 0.25*rhythmScore
score = 0.85*base + 0.10*themeOverlap + 0.05*isTop
```

- Drop hits with `score < 0.40` or `pitchScore < 0.5`.
- Remove duplicate hits whose spans overlap within the same song.
- Keep at most `maxPerSong` (default 3) hits per song, sort descending, and truncate to `limit`.

## 4. Frozen HTTP API

- The server listens on port 8080 by default.
- By default, CORS allows `http://localhost:5173` and `http://127.0.0.1:5173`. Use `--allow-origin` / `MUSISEARCH_ALLOWED_ORIGINS` to set the allowed origins for a deploy.
- All JSON uses camelCase.
- Errors use HTTP status 400, 404 or 500 with this body: `{ error: { code: "bad_request"|"query_too_short"|"not_found"|"internal", message: string } }`.
- The deploy hardening layer adds statuses with the same body: 413 `payload_too_large` (search body over 64 KB), 429 `rate_limited` (per-IP limit with a `Retry-After` header; default 60 searches/min) and 503 `timeout` (request took over 10 s). A search with more than 256 `notes` entries, rests included, returns 400 `bad_request`.

```ts
type Mode = "exact" | "any";
interface KeySig { fifths: number; mode: "major" | "minor" | null }
interface TimeSig { beats: number; beatType: number }
interface Span { startMeasure: number; endMeasure: number;             // 1-based ordinal measure index
                 startBeat: number; endBeat: number;                   // quarter beats into that measure
                 startMeasureLabel: string; endMeasureLabel: string }  // MusicXML @number
interface SongSummary { id: string; title: string; composer: string | null; genres: string[];
  format: "musicxml" | "midi"; fileName: string; fileUrl: string;       // "/api/songs/{id}/file"
  key: KeySig | null; keyName: string | null;
  timeSignature: TimeSig | null; tempoBpm: number | null;
  measureCount: number; lineCount: number; themeCount: number }
interface LineInfo { lineId: number; kind: "skyline" | "bass" | "voice"; part: string | null;
  staff: number | null; voice: string | null; track: number | null; isTop: boolean; noteCount: number }
interface NoteOut { midi: number; onset: number; duration: number; measure: number; beat: number }
interface ThemeOccurrence extends Span { lineId: number }
interface Theme { themeId: number; noteCount: number; occurrences: ThemeOccurrence[] }
interface SongDetail extends SongSummary { lines: LineInfo[]; themes: Theme[] }

// GET /api/health -> { status: "ok"; version: string; songCount: number; lineCount: number; noteCount: number; buildMs: number }
// GET /api/songs?q=&genre= -> { songs: SongSummary[]; total: number }
// GET /api/songs/:id -> SongDetail
// GET /api/songs/:id/file -> raw bytes (musicxml+xml / vnd.recordare.musicxml / audio/midi)
// GET /api/songs/:id/lines/:lineId/notes?fromMeasure=&toMeasure= -> { lineId: number; notes: NoteOut[] }
// GET /api/facets -> { genres: {name,count}[]; keys: {key: KeySig; name: string; count}[];
//     timeSignatures: {timeSignature: TimeSig; count}[]; tempo: {min,max} | null; composers: {name,count}[] }

// POST /api/search
interface QueryNote { midi: number | null; duration: number }          // null = rest; quarters
interface Filters { tempoMin?: number; tempoMax?: number; keys?: KeySig[]; timeSignatures?: TimeSig[]; genres?: string[] }
interface SearchRequest { notes: QueryNote[]; mode: Mode; filters?: Filters; limit?: number /*20, max 100*/; maxPerSong?: number /*3*/ }
interface MatchedNote extends NoteOut { queryIndex: number | null }
interface SearchResult { rank: number; song: SongSummary; line: LineInfo; span: Span; score: number;
  scoreBreakdown: { pitch: number; rhythm: number; theme: number; topLine: number };
  transposition: number;            // scorePitch = queryPitch + transposition
  themeId: number | null; matchedNotes: MatchedNote[] }
interface SearchResponse { results: SearchResult[]; queryNoteCount: number; mode: Mode; tookMs: number; candidatesConsidered: number }
```

## 5. web/

- **Setup:** Vite (port 5173), React and TypeScript. Dependencies are opensheetmusicdisplay, tone and vitest. `VITE_API_BASE` defaults to `http://localhost:8080`.
- **Shared code:**
  - `api/types.ts` holds the types from §4.
  - `api/client.ts` is the API client, with a mock mode when `VITE_MOCK=1`.
  - `state/queryReducer.ts` handles editing and undo/redo.
  - `lib/music.ts` and `lib/keymap.ts`.
  - `hooks/usePlayback.ts` handles playback with Tone.js.
  - `hooks/useHumming.ts` records the microphone (at most 20 s) and `lib/humming.ts` turns it into notes in a Web Worker: YIN pitch tracking with Viterbi smoothing, note segmentation, joint rounding to semitones (allows for off-key and drifting singers), then tempo estimation and rhythm quantization. The server only receives a normal relative-mode search.
- **Components:**
  - **Query side:** PianoKeyboard, DurationPicker, NoteList, QueryBar (exact/any toggle), FiltersPanel.
  - **Results side:** ResultsList, ResultCard, ThemeBadge, ScoreExcerpt (OSMD rendering of the matched measures with highlights) and PianoRoll (for MIDI results).
- **Computer keyboard shortcuts:**

  | Keys | Action |
  |---|---|
  | `A W S E D F T G Y H U J K` | Notes C to C (one octave up) |
  | Z / X | Octave down / up |
  | 1–5 | Duration |
  | `.` | Dotted |
  | R | Rest |
  | Backspace | Delete |
  | Ctrl+Z / Ctrl+Shift+Z | Undo / redo |
  | Space | Play |
  | Enter | Search |

## 6. Snapshot storage (`persist.rs`)

- **Format:** magic `MSIX`, `u32` format version, then a [postcard](https://docs.rs/postcard)-encoded payload: header + songs (with corpus-relative paths) + lines + both n-gram indexes (CSR postings + offset map) + facets + note count.
- **Header:** `format_version`, `engine_version` (`CARGO_PKG_VERSION`), [`BuildParams`](engine/src/config.rs) (gram sizes, pruning thresholds, theme knobs, line/note clamps), canonical corpus root path, and [`CorpusFingerprint`](engine/src/persist.rs) (score file count, total bytes, max mtime). On load, any mismatch logs the reason and triggers a full rebuild.
- **Atomic write:** temp `*.msidx.tmp` beside the target, `sync_all`, then `rename`.
- **CLI:** `musisearch build-index --out FILE`; `--index-file FILE` on other subcommands and `musisearch-server [--rebuild-index]`.
- **Cloud backend:** implement [`SnapshotStore`](engine/src/persist.rs) (`read_bytes` / `write_bytes`) for Google Cloud Storage or Firebase Storage—download blob bytes, call the same decode/validate path as `read_snapshot`, upload encoded bytes on save. Catalog and ingest code stay unchanged; only swap the store at the server/CLI boundary.

## 7. Tests

- **Engine unit tests:** MusicXML parsing (divisions, backup/forward, chords, ties, voices, tempo), mxl, MIDI, lines, rhythm, key packing, Smith–Waterman, themes and filters.
- **Engine integration tests** build their queries from the parsed corpus:
  - A Twinkle query transposed by +5 is found in `any` mode with t=-5 and missed in `exact` mode. Shifts of ±12 and ±24 are found in `exact` mode, and shifts one semitone off are rejected.
  - Happy Birthday is found with one wrong note.
  - Rhythm affects ranking.
  - The Entertainer and Bach are found.
  - The `force_index` path returns the same top result.
  - Genre filters work.
  - Themes are detected.
- **API tests:** run with tower `oneshot`.
- **Persistence tests:** snapshot round-trip (identical search + health JSON), stale fingerprint rebuild, header mismatch rebuild, truncated file error + rebuild.
- **Web tests:** vitest for the reducer, keymap and durations.
