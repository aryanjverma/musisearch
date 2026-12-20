// Mirrors docs/DESIGN.md §4 (frozen HTTP API). Keep in sync with engine/src/api/types.rs.

export type Mode = 'exact' | 'any'

export interface KeySig {
  fifths: number
  mode: 'major' | 'minor' | null
}

export interface TimeSig {
  beats: number
  beatType: number
}

export interface Span {
  /** 1-based ordinal measure index */
  startMeasure: number
  endMeasure: number
  /** quarter beats into that measure */
  startBeat: number
  endBeat: number
  /** MusicXML @number */
  startMeasureLabel: string
  endMeasureLabel: string
}

export interface SongSummary {
  id: string
  title: string
  composer: string | null
  genres: string[]
  /** Instrument families, e.g. ["piano", "solo piano"] or ["strings", "woodwinds"] */
  instruments: string[]
  format: 'musicxml' | 'midi'
  fileName: string
  /** "/api/songs/{id}/file" */
  fileUrl: string
  key: KeySig | null
  keyName: string | null
  timeSignature: TimeSig | null
  tempoBpm: number | null
  measureCount: number
  lineCount: number
  themeCount: number
}

type LineKind = 'skyline' | 'bass' | 'voice'

export interface LineInfo {
  lineId: number
  kind: LineKind
  part: string | null
  staff: number | null
  voice: string | null
  track: number | null
  isTop: boolean
  noteCount: number
}

export interface NoteOut {
  midi: number
  onset: number
  duration: number
  measure: number
  beat: number
}

interface ThemeOccurrence extends Span {
  lineId: number
}

export interface Theme {
  themeId: number
  noteCount: number
  occurrences: ThemeOccurrence[]
}

export interface HealthResponse {
  status: 'ok'
  version: string
  songCount: number
  lineCount: number
  noteCount: number
  buildMs: number
}

export interface LineNotesResponse {
  lineId: number
  notes: NoteOut[]
}

interface NamedCount {
  name: string
  count: number
}

interface KeyFacet {
  key: KeySig
  name: string
  count: number
}

interface TimeSigFacet {
  timeSignature: TimeSig
  count: number
}

export interface FacetsResponse {
  genres: NamedCount[]
  instruments: NamedCount[]
  keys: KeyFacet[]
  timeSignatures: TimeSigFacet[]
  tempo: { min: number; max: number } | null
  composers: NamedCount[]
}

export interface QueryNote {
  /** null = rest */
  midi: number | null
  /** quarters */
  duration: number
}

export interface Filters {
  tempoMin?: number
  tempoMax?: number
  keys?: KeySig[]
  timeSignatures?: TimeSig[]
  genres?: string[]
  /** a song passes if it has any of these instrument families */
  instruments?: string[]
}

export interface SearchRequest {
  notes: QueryNote[]
  mode: Mode
  filters?: Filters
  /** default 20, max 100 */
  limit?: number
  /** default 3 */
  maxPerSong?: number
}

export interface MatchedNote extends NoteOut {
  queryIndex: number | null
}

export interface ScoreBreakdown {
  pitch: number
  rhythm: number
  theme: number
  topLine: number
}

export interface SearchResult {
  rank: number
  song: SongSummary
  line: LineInfo
  span: Span
  score: number
  scoreBreakdown: ScoreBreakdown
  /** scorePitch = queryPitch + transposition */
  transposition: number
  themeId: number | null
  matchedNotes: MatchedNote[]
  /** Matches of the query in this song, including this one (repeats of a theme, etc.). */
  matchCount: number
  /** The other matches in this song, best first. */
  repeats: RepeatMatch[]
}

interface RepeatMatch {
  lineId: number
  span: Span
  score: number
}

export interface SearchResponse {
  results: SearchResult[]
  queryNoteCount: number
  mode: Mode
  tookMs: number
  candidatesConsidered: number
}

type ApiErrorCode = 'bad_request' | 'query_too_short' | 'not_found' | 'rate_limited' | 'internal'

export interface ApiErrorBody {
  error: { code: ApiErrorCode; message: string }
}
