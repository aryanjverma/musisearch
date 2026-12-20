// Fixture data + a small in-browser search so the UI works without the Rust server (VITE_MOCK=1).
// The search loosely follows docs/DESIGN.md §3 (interval matching, rhythm ratios, score formula); it's not the real engine.

import { keySigName, measureQuarters } from '../lib/music'
import { notesToMusicXml } from '../lib/musicxml'
import { ApiError } from './errors'
import type {
  FacetsResponse,
  HealthResponse,
  KeySig,
  LineInfo,
  LineNotesResponse,
  MatchedNote,
  NoteOut,
  QueryNote,
  SearchRequest,
  SearchResponse,
  SearchResult,
  SongDetail,
  SongsResponse,
  SongSummary,
  Theme,
  TimeSig,
} from './types'

type Seq = [number | null, number][]

interface FixtureLine {
  info: Omit<LineInfo, 'noteCount' | 'lineId'>
  seq: Seq
}

interface Fixture {
  id: string
  title: string
  composer: string | null
  genres: string[]
  format: 'musicxml' | 'midi'
  fileName: string
  key: KeySig | null
  timeSignature: TimeSig | null
  tempoBpm: number | null
  lines: FixtureLine[]
  /** theme occurrences as [lineIndex, startNote, endNote] (inclusive) */
  themes: { occ: [number, number, number][] }[]
}


const twinkleMelody: Seq = [
  [60, 1], [60, 1], [67, 1], [67, 1], [69, 1], [69, 1], [67, 2],
  [65, 1], [65, 1], [64, 1], [64, 1], [62, 1], [62, 1], [60, 2],
  [67, 1], [67, 1], [65, 1], [65, 1], [64, 1], [64, 1], [62, 2],
  [67, 1], [67, 1], [65, 1], [65, 1], [64, 1], [64, 1], [62, 2],
  [60, 1], [60, 1], [67, 1], [67, 1], [69, 1], [69, 1], [67, 2],
  [65, 1], [65, 1], [64, 1], [64, 1], [62, 1], [62, 1], [60, 2],
]
const twinkleBass: Seq = [
  [48, 2], [52, 2], [53, 2], [48, 2], [50, 2], [48, 2], [43, 2], [48, 2],
  [48, 2], [50, 2], [48, 2], [43, 2], [48, 2], [50, 2], [48, 2], [43, 2],
  [48, 2], [52, 2], [53, 2], [48, 2], [50, 2], [48, 2], [43, 2], [48, 2],
]

const hb: Seq = [
  [null, 2], [67, 0.75], [67, 0.25],
  [69, 1], [67, 1], [72, 1],
  [71, 2], [67, 0.75], [67, 0.25],
  [69, 1], [67, 1], [74, 1],
  [72, 2], [67, 0.75], [67, 0.25],
  [79, 1], [76, 1], [72, 1],
  [71, 1], [69, 1], [77, 0.75], [77, 0.25],
  [76, 1], [72, 1], [74, 1],
  [72, 3],
]
const hbBass: Seq = [
  [null, 3], [48, 3], [55, 3], [55, 3], [48, 3], [53, 3], [53, 3], [55, 3], [48, 3],
]

const entertainer: Seq = [
  [null, 1.5], [74, 0.25], [75, 0.25],
  [76, 0.25], [84, 0.5], [76, 0.25], [84, 0.5], [76, 0.25], [84, 0.25],
  [84, 1.5], [84, 0.25], [86, 0.25],
  [87, 0.25], [88, 0.25], [84, 0.25], [86, 0.25], [88, 0.5], [83, 0.25], [86, 0.25],
  [84, 1.5], [74, 0.25], [75, 0.25],
  [76, 0.25], [84, 0.5], [76, 0.25], [84, 0.5], [76, 0.25], [84, 0.25],
  [84, 1.5], [81, 0.25], [79, 0.25],
  [78, 0.25], [81, 0.25], [84, 0.25], [88, 0.25], [86, 0.25], [84, 0.25], [81, 0.25], [86, 0.25],
  [86, 2],
]
const entertainerBass: Seq = [
  [null, 2], [48, 0.5], [55, 0.5], [52, 0.5], [55, 0.5], [41, 0.5], [57, 0.5], [53, 0.5], [57, 0.5],
  [43, 0.5], [55, 0.5], [47, 0.5], [55, 0.5], [48, 0.5], [55, 0.5], [52, 0.5], [55, 0.5],
  [41, 0.5], [57, 0.5], [53, 0.5], [57, 0.5], [42, 0.5], [57, 0.5], [54, 0.5], [57, 0.5], [43, 2],
]

const clementi: Seq = [
  [72, 2], [76, 1], [72, 1],
  [67, 1], [67, 1], [67, 2],
  [72, 2], [76, 1], [72, 1],
  [67, 2], [79, 2],
  [77, 0.5], [76, 0.5], [74, 0.5], [72, 0.5], [71, 0.5], [72, 0.5], [74, 0.5], [72, 0.5],
  [71, 2], [67, 2],
  [72, 2], [76, 1], [72, 1],
  [67, 1], [67, 1], [67, 2],
  [72, 2], [76, 1], [72, 1],
  [67, 2], [79, 2],
  [77, 0.5], [76, 0.5], [74, 0.5], [72, 0.5], [71, 0.5], [69, 0.5], [67, 0.5], [71, 0.5],
  [72, 4],
]
const clementiBass: Seq = [
  [48, 1], [55, 1], [52, 1], [55, 1], [48, 1], [55, 1], [52, 1], [55, 1],
  [48, 1], [55, 1], [52, 1], [55, 1], [47, 1], [55, 1], [50, 1], [55, 1],
  [48, 1], [53, 1], [50, 1], [53, 1], [43, 2], [43, 2],
]

function arpeggio(notes: number[]): Seq {
  const bar: Seq = notes.map((m) => [m, 0.25])
  return [...bar, ...bar]
}
const bach: Seq = [
  ...arpeggio([60, 64, 67, 72, 76, 67, 72, 76]),
  ...arpeggio([60, 62, 69, 74, 77, 69, 74, 77]),
  ...arpeggio([59, 62, 67, 74, 77, 67, 74, 77]),
  ...arpeggio([60, 64, 67, 72, 76, 67, 72, 76]),
  ...arpeggio([60, 64, 69, 76, 81, 69, 76, 81]),
  ...arpeggio([60, 62, 66, 69, 74, 66, 69, 74]),
  ...arpeggio([59, 62, 67, 74, 79, 67, 74, 79]),
  ...arpeggio([59, 60, 64, 67, 72, 64, 67, 72]),
]
const bachBass: Seq = [[48, 4], [48, 4], [47, 4], [48, 4], [48, 4], [48, 4], [47, 4], [47, 4]]

const fixtures: Fixture[] = [
  {
    id: 'twinkle',
    title: 'Twinkle Twinkle Little Star',
    composer: 'Traditional',
    genres: ['children', 'folk'],
    format: 'midi',
    fileName: 'twinkle.mid',
    key: { fifths: 0, mode: 'major' },
    timeSignature: { beats: 4, beatType: 4 },
    tempoBpm: 100,
    lines: [
      { info: { kind: 'skyline', part: null, staff: null, voice: null, track: 1, isTop: true }, seq: twinkleMelody },
      { info: { kind: 'bass', part: null, staff: null, voice: null, track: 2, isTop: false }, seq: twinkleBass },
    ],
    themes: [{ occ: [[0, 0, 13], [0, 28, 41]] }],
  },
  {
    id: 'happy-birthday',
    title: 'Happy Birthday to You',
    composer: 'Patty & Mildred Hill',
    genres: ['celebration', 'folk'],
    format: 'midi',
    fileName: 'happy-birthday.mid',
    key: { fifths: 0, mode: 'major' },
    timeSignature: { beats: 3, beatType: 4 },
    tempoBpm: 120,
    lines: [
      { info: { kind: 'skyline', part: null, staff: null, voice: null, track: 1, isTop: true }, seq: hb },
      { info: { kind: 'bass', part: null, staff: null, voice: null, track: 1, isTop: false }, seq: hbBass },
    ],
    themes: [],
  },
  {
    id: 'joplin-the-entertainer',
    title: 'The Entertainer',
    composer: 'Scott Joplin',
    genres: ['ragtime'],
    format: 'musicxml',
    fileName: 'joplin-the-entertainer.musicxml',
    key: { fifths: 0, mode: 'major' },
    timeSignature: { beats: 2, beatType: 4 },
    tempoBpm: 72,
    lines: [
      { info: { kind: 'skyline', part: 'P1', staff: 1, voice: null, track: null, isTop: true }, seq: entertainer },
      { info: { kind: 'bass', part: 'P1', staff: 2, voice: null, track: null, isTop: false }, seq: entertainerBass },
    ],
    themes: [{ occ: [[0, 2, 8], [0, 20, 26]] }],
  },
  {
    id: 'clementi-sonatina-op36-no1',
    title: 'Sonatina in C, Op. 36 No. 1 — I. Allegro',
    composer: 'Muzio Clementi',
    genres: ['classical', 'sonatina'],
    format: 'musicxml',
    fileName: 'clementi-sonatina-op36-no1.musicxml',
    key: { fifths: 0, mode: 'major' },
    timeSignature: { beats: 4, beatType: 4 },
    tempoBpm: 132,
    lines: [
      { info: { kind: 'voice', part: 'P1', staff: 1, voice: '1', track: null, isTop: true }, seq: clementi },
      { info: { kind: 'bass', part: 'P1', staff: 2, voice: null, track: null, isTop: false }, seq: clementiBass },
    ],
    themes: [{ occ: [[0, 0, 9], [0, 22, 31]] }],
  },
  {
    id: 'bach-prelude-c-bwv846',
    title: 'Prelude in C major, BWV 846',
    composer: 'Johann Sebastian Bach',
    genres: ['baroque', 'classical'],
    format: 'musicxml',
    fileName: 'bach-prelude-c-bwv846.musicxml',
    key: { fifths: 0, mode: 'major' },
    timeSignature: { beats: 4, beatType: 4 },
    tempoBpm: 66,
    lines: [
      { info: { kind: 'skyline', part: 'P1', staff: 1, voice: null, track: null, isTop: true }, seq: bach },
      { info: { kind: 'voice', part: 'P1', staff: 2, voice: '5', track: null, isTop: false }, seq: bachBass },
    ],
    themes: [],
  },
]

// ---- derived catalog ----

interface CatLine {
  info: LineInfo
  notes: NoteOut[]
}
interface CatSong {
  summary: SongSummary
  lines: CatLine[]
  themes: Theme[]
  seq: Seq
}

function seqToNotes(seq: Seq, ts: TimeSig | null): NoteOut[] {
  const bar = measureQuarters(ts)
  const out: NoteOut[] = []
  let t = 0
  for (const [m, d] of seq) {
    if (m !== null) {
      const measure = Math.floor(t / bar + 1e-9) + 1
      out.push({ midi: m, onset: t, duration: d, measure, beat: +(t - (measure - 1) * bar).toFixed(4) })
    }
    t += d
  }
  return out
}

let nextLineId = 0
const catalog: CatSong[] = fixtures.map((f) => {
  const lines: CatLine[] = f.lines.map((l) => {
    const notes = seqToNotes(l.seq, f.timeSignature)
    return { info: { ...l.info, lineId: nextLineId++, noteCount: notes.length }, notes }
  })
  const total = f.lines[0].seq.reduce((s, [, d]) => s + d, 0)
  const measureCount = Math.ceil(total / measureQuarters(f.timeSignature) - 1e-9)
  const themes: Theme[] = f.themes.map((th, i) => ({
    themeId: i,
    noteCount: th.occ[0][2] - th.occ[0][1] + 1,
    occurrences: th.occ.map(([li, a, b]) => ({ lineId: lines[li].info.lineId, ...spanOf(lines[li].notes, a, b) })),
  }))
  const summary: SongSummary = {
    id: f.id,
    title: f.title,
    composer: f.composer,
    genres: f.genres,
    instruments: ['piano', 'solo piano'],
    format: f.format,
    fileName: f.fileName,
    fileUrl: `/api/songs/${f.id}/file`,
    key: f.key,
    keyName: f.key ? keySigName(f.key) : null,
    timeSignature: f.timeSignature,
    tempoBpm: f.tempoBpm,
    measureCount,
    lineCount: lines.length,
    themeCount: themes.length,
  }
  return { summary, lines, themes, seq: f.lines[0].seq }
})

function spanOf(notes: NoteOut[], a: number, b: number) {
  const s = notes[a]
  const e = notes[b]
  return {
    startMeasure: s.measure,
    endMeasure: e.measure,
    startBeat: s.beat,
    endBeat: e.beat,
    startMeasureLabel: String(s.measure),
    endMeasureLabel: String(e.measure),
  }
}

function delay<T>(value: T, ms = 120 + Math.random() * 200, signal?: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const id = setTimeout(() => resolve(value), ms)
    signal?.addEventListener('abort', () => {
      clearTimeout(id)
      reject(new DOMException('Aborted', 'AbortError'))
    })
  })
}

function findSong(id: string): CatSong {
  const s = catalog.find((c) => c.summary.id === id)
  if (!s) throw new ApiError(404, 'not_found', `song not found: ${id}`)
  return s
}

// ---- endpoints ----

export function mockHealth(): Promise<HealthResponse> {
  const lines = catalog.flatMap((s) => s.lines)
  return delay({
    status: 'ok',
    version: '0.1.0-mock',
    songCount: catalog.length,
    lineCount: lines.length,
    noteCount: lines.reduce((n, l) => n + l.notes.length, 0),
    buildMs: 12,
  })
}

export function mockListSongs(params: { q?: string; genre?: string }): Promise<SongsResponse> {
  const q = params.q?.toLowerCase().trim()
  const g = params.genre?.toLowerCase().trim()
  const songs = catalog
    .map((c) => c.summary)
    .filter((s) => !q || s.title.toLowerCase().includes(q) || (s.composer ?? '').toLowerCase().includes(q))
    .filter((s) => !g || s.genres.some((x) => x.toLowerCase() === g))
  return delay({ songs, total: songs.length })
}

export async function mockGetSong(id: string): Promise<SongDetail> {
  await delay(null)
  const s = findSong(id)
  return { ...s.summary, lines: s.lines.map((l) => l.info), themes: s.themes }
}

export function mockFacets(): Promise<FacetsResponse> {
  const songs = catalog.map((c) => c.summary)
  const count = <K>(items: K[], keyOf: (k: K) => string) => {
    const m = new Map<string, { item: K; count: number }>()
    for (const it of items) {
      const k = keyOf(it)
      const cur = m.get(k)
      if (cur) cur.count++
      else m.set(k, { item: it, count: 1 })
    }
    return [...m.values()].sort((a, b) => b.count - a.count)
  }
  const tempos = songs.map((s) => s.tempoBpm).filter((t): t is number => t !== null)
  return delay({
    genres: count(songs.flatMap((s) => s.genres), (g) => g).map(({ item, count }) => ({ name: item, count })),
    instruments: [
      { name: 'piano', count: songs.length },
      { name: 'solo piano', count: songs.length },
    ],
    keys: count(songs.map((s) => s.key).filter((k): k is KeySig => k !== null), (k) => `${k.fifths}:${k.mode}`).map(
      ({ item, count }) => ({ key: item, name: keySigName(item), count }),
    ),
    timeSignatures: count(
      songs.map((s) => s.timeSignature).filter((t): t is TimeSig => t !== null),
      (t) => `${t.beats}/${t.beatType}`,
    ).map(({ item, count }) => ({ timeSignature: item, count })),
    tempo: tempos.length ? { min: Math.min(...tempos), max: Math.max(...tempos) } : null,
    composers: count(songs.map((s) => s.composer).filter((c): c is string => c !== null), (c) => c).map(
      ({ item, count }) => ({ name: item, count }),
    ),
  })
}

export async function mockLineNotes(
  songId: string,
  lineId: number,
  range: { fromMeasure?: number; toMeasure?: number },
): Promise<LineNotesResponse> {
  await delay(null)
  const line = findSong(songId).lines.find((l) => l.info.lineId === lineId)
  if (!line) throw new ApiError(404, 'not_found', `line not found: ${lineId}`)
  const from = range.fromMeasure ?? 1
  const to = range.toMeasure ?? Number.MAX_SAFE_INTEGER
  return { lineId, notes: line.notes.filter((n) => n.measure >= from && n.measure <= to) }
}

export async function mockFile(songId: string): Promise<string> {
  await delay(null)
  const s = findSong(songId)
  const notes: QueryNote[] = s.seq.map(([midi, duration]) => ({ midi, duration }))
  return notesToMusicXml(notes, {
    timeSig: s.summary.timeSignature ?? undefined,
    title: s.summary.title,
    fifths: s.summary.key?.fifths,
    tempo: s.summary.tempoBpm ?? undefined,
  })
}

// ---- search ----

function bucket(ratio: number): number {
  return Math.max(-4, Math.min(4, Math.round(2 * Math.log2(ratio))))
}

export async function mockSearch(req: SearchRequest, signal?: AbortSignal): Promise<SearchResponse> {
  const started = performance.now()
  // Collapse rests into the previous note's inter-onset interval (§3 Query); remember original indices.
  const q: { midi: number; ioi: number; index: number }[] = []
  req.notes.forEach((n, index) => {
    if (n.midi === null) {
      if (q.length) q[q.length - 1].ioi += n.duration
    } else q.push({ midi: n.midi, ioi: n.duration, index })
  })
  if (q.length < 4) {
    await delay(null, 80, signal)
    throw new ApiError(400, 'query_too_short', `query needs at least 4 notes, got ${q.length}`)
  }
  if (q.length > 64) throw new ApiError(400, 'bad_request', 'query has more than 64 notes')

  const qIv = q.slice(1).map((n, i) => n.midi - q[i].midi)
  const qRh = q.map((n, i) => (i === 0 ? 0 : bucket(n.ioi / q[i - 1].ioi)))
  const f = req.filters ?? {}
  const results: SearchResult[] = []
  let considered = 0

  for (const song of catalog) {
    const s = song.summary
    if (f.tempoMin !== undefined || f.tempoMax !== undefined) {
      if (s.tempoBpm === null) continue
      if (f.tempoMin !== undefined && s.tempoBpm < f.tempoMin) continue
      if (f.tempoMax !== undefined && s.tempoBpm > f.tempoMax) continue
    }
    if (f.keys?.length && !f.keys.some((k) => s.key && k.fifths === s.key.fifths && (k.mode === null || k.mode === s.key.mode)))
      continue
    if (
      f.timeSignatures?.length &&
      !f.timeSignatures.some((t) => s.timeSignature && t.beats === s.timeSignature.beats && t.beatType === s.timeSignature.beatType)
    )
      continue
    if (f.genres?.length && !f.genres.some((g) => s.genres.some((x) => x.toLowerCase() === g.toLowerCase()))) continue
    if (f.instruments?.length && !f.instruments.some((i) => i === 'piano' || i === 'solo piano')) continue

    const hits: SearchResult[] = []
    for (const line of song.lines) {
      const ns = line.notes
      for (let start = 0; start + q.length <= ns.length; start++) {
        considered++
        const win = ns.slice(start, start + q.length)
        let pitchPts = 0
        for (let i = 0; i < qIv.length; i++) {
          const d = Math.abs(qIv[i] - (win[i + 1].midi - win[i].midi))
          pitchPts += d === 0 ? 2 : d === 1 ? 1 : -1
        }
        const pitch = Math.max(0, Math.min(1, pitchPts / (2 * qIv.length)))
        if (pitch < 0.5) continue
        const diffs = win.map((n, i) => n.midi - q[i].midi).sort((a, b) => a - b)
        const transposition = diffs[Math.floor(diffs.length / 2)]
        if (req.mode === 'exact' && ((transposition % 12) + 12) % 12 !== 0) continue
        const iois = win.map((n, i) => (i + 1 < win.length ? win[i + 1].onset - n.onset : n.duration))
        let rh = 0
        for (let i = 1; i < win.length; i++) rh += Math.max(0, 1 - Math.abs(qRh[i] - bucket(iois[i] / iois[i - 1])) / 2)
        const rhythm = rh / (win.length - 1)
        const inTheme = song.themes.find((t) =>
          t.occurrences.some(
            (o) => o.lineId === line.info.lineId && win[0].measure <= o.endMeasure && win[win.length - 1].measure >= o.startMeasure,
          ),
        )
        const theme = inTheme ? 1 : 0
        const score = 0.85 * (0.75 * pitch + 0.25 * rhythm) + 0.1 * theme + 0.05 * (line.info.isTop ? 1 : 0)
        if (score < 0.4) continue
        const matchedNotes: MatchedNote[] = win.map((n, i) => ({ ...n, queryIndex: q[i].index }))
        const last = win[win.length - 1]
        hits.push({
          rank: 0,
          song: s,
          line: line.info,
          span: {
            startMeasure: win[0].measure,
            endMeasure: last.measure,
            startBeat: win[0].beat,
            endBeat: last.beat,
            startMeasureLabel: String(win[0].measure),
            endMeasureLabel: String(last.measure),
          },
          score,
          scoreBreakdown: { pitch, rhythm, theme, topLine: line.info.isTop ? 1 : 0 },
          transposition,
          themeId: inTheme ? inTheme.themeId : null,
          matchedNotes,
          matchCount: 1,
          repeats: [],
        })
      }
    }
    // One result per song, like the engine: best match first, non-overlapping near-equal matches are repeats.
    hits.sort((a, b) => b.score - a.score)
    const kept: SearchResult[] = []
    for (const h of hits) {
      const overlaps = kept.some((k) => h.span.startMeasure <= k.span.endMeasure && h.span.endMeasure >= k.span.startMeasure)
      if (!overlaps) kept.push(h)
    }
    if (kept.length > 0) {
      const [best, ...rest] = kept
      const repeats = rest.filter((h) => h.score >= best.score - 0.05).map((h) => ({ lineId: h.line.lineId, span: h.span, score: h.score }))
      const boosted = Math.min(1, best.score + 0.01 * Math.min(repeats.length, 4))
      results.push({ ...best, score: boosted, matchCount: 1 + repeats.length, repeats })
    }
  }

  results.sort((a, b) => b.score - a.score)
  const limited = results.slice(0, Math.min(req.limit ?? 20, 100)).map((r, i) => ({ ...r, rank: i + 1 }))
  return delay(
    {
      results: limited,
      queryNoteCount: q.length,
      mode: req.mode,
      tookMs: Math.round((performance.now() - started) * 10) / 10,
      candidatesConsidered: considered,
    },
    200 + Math.random() * 200,
    signal,
  )
}
