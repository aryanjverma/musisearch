import type { QueryNote, TimeSig } from '../api/types'
import { durationQuarters, measureQuarters, type DurationName } from '../lib/music'
import { applyAccidental, clampMidi, letterToMidi, type AccidentalKind } from '../lib/pitch'

export const MAX_QUERY_NOTES = 64
export const MIN_QUERY_NOTES = 4
const HISTORY_LIMIT = 200

export interface EditorNote {
  id: number
  /** null = rest */
  midi: number | null
  value: DurationName
  dotted: boolean
  /** Three contiguous notes share the first member's ID. */
  triplet?: number
}

export type ClefSetting = 'auto' | 'treble' | 'bass'

/** Value whose triplet (3 notes) lasts as long as the key, e.g. quarter -> triplet eighths. */
export const TRIPLET_OF: Partial<Record<DurationName, DurationName>> = {
  whole: 'half',
  half: 'quarter',
  quarter: 'eighth',
  eighth: 'sixteenth',
}
/** Inverse of TRIPLET_OF: the plain value a whole triplet group lasts. */
const GROUP_VALUE: Partial<Record<DurationName, DurationName>> = {
  half: 'whole',
  quarter: 'half',
  eighth: 'quarter',
  sixteenth: 'eighth',
}

interface Snapshot {
  notes: EditorNote[]
  /** Selected note (blue), the active end of a range. Always set while there are notes; null only when empty. */
  selected: number | null
  /** Other end of a Shift range selection, or null for a single note. */
  anchor: number | null
  /** Insertion point: always selected + 1 (new notes go right after the selected note), 0 when empty. */
  cursor: number
  /** Right after making a triplet: the next pitch fills this slot of the group. */
  tripletEntry: { group: number; slot: number } | null
}

export interface QueryState extends Snapshot {
  /** Note value used for the next note entered (mirrors the selected note) */
  value: DurationName
  dotted: boolean
  /** Display / letter-entry settings (not part of the query sent to the server, not undoable). */
  keyFifths: number
  timeSig: TimeSig
  clef: ClefSetting
  /** Last pitch entered or changed, for audible feedback; `seq` changes on every such edit. */
  sound: { midi: number; seq: number } | null
  past: Snapshot[]
  future: Snapshot[]
  nextId: number
}

export type QueryAction =
  /** Piano key: inserts after the selected note (inside a triplet: fills its next slot). */
  | { type: 'addNote'; midi: number }
  /** Staff click: same as addNote. */
  | { type: 'insertNote'; midi: number }
  /** Letter key (0..6 = C..B): same as addNote, nearest octave to the previous pitch. */
  | { type: 'letter'; letter: number }
  /** Rest: same as addNote. */
  | { type: 'addRest' }
  | { type: 'setPitch'; index: number; midi: number }
  /** Selected note or range. */
  | { type: 'transpose'; semitones: number }
  | { type: 'accidental'; kind: AccidentalKind }
  /** Delete the selection; the previous note becomes selected. */
  | { type: 'backspace' }
  /** Delete the selection; the next note becomes selected. */
  | { type: 'delete' }
  | { type: 'deleteAt'; index: number }
  | { type: 'clear' }
  | { type: 'undo' }
  | { type: 'redo' }
  /** Selected note's (or range's) length; also the length of following notes. */
  | { type: 'setDuration'; value: DurationName }
  | { type: 'toggleDot' }
  /** T: turn the selected note into a triplet lasting as long (quarter -> 3 triplet eighths). */
  | { type: 'makeTriplet' }
  /** `extend` (Shift): grow a range from the current selection instead of moving it. */
  | { type: 'select'; index: number; extend?: boolean }
  | { type: 'moveLeft'; extend?: boolean }
  | { type: 'moveRight'; extend?: boolean }
  | { type: 'moveTo'; to: 'start' | 'end'; extend?: boolean }
  | { type: 'selectAll' }
  /** Esc: stop filling a triplet, or collapse a range. */
  | { type: 'escape' }
  | { type: 'setKey'; fifths: number }
  | { type: 'setTimeSig'; timeSig: TimeSig }
  | { type: 'setClef'; clef: ClefSetting }
  | { type: 'load'; notes: { midi: number | null; value: DurationName; dotted?: boolean }[] }

export const initialQueryState: QueryState = {
  notes: [],
  selected: null,
  anchor: null,
  cursor: 0,
  tripletEntry: null,
  value: 'quarter',
  dotted: false,
  keyFifths: 0,
  timeSig: { beats: 4, beatType: 4 },
  clef: 'auto',
  sound: null,
  past: [],
  future: [],
  nextId: 1,
}

const snap = (s: QueryState): Snapshot => ({
  notes: s.notes,
  selected: s.selected,
  anchor: s.anchor,
  cursor: s.cursor,
  tripletEntry: s.tripletEntry,
})

type Edit = Partial<QueryState> & Pick<Snapshot, 'notes' | 'selected' | 'cursor'>

/** Apply an undoable edit: push the current notes/selection onto the history. Rejected if a triplet would cross a bar line. */
function commit(state: QueryState, next: Edit): QueryState {
  if (!tripletsFit(next.notes, next.timeSig ?? state.timeSig)) return state
  const past = [...state.past, snap(state)]
  if (past.length > HISTORY_LIMIT) past.shift()
  return { ...state, anchor: null, tripletEntry: null, ...next, past, future: [] }
}

function tripletsFit(notes: EditorNote[], ts: TimeSig): boolean {
  const bar = measureQuarters(ts)
  let position = 0
  for (let i = 0; i < notes.length; i++) {
    const n = notes[i]
    if (n.triplet !== undefined && (i === 0 || notes[i - 1].triplet !== n.triplet)) {
      const group = notes.slice(i, i + 3)
      const pos = position % bar
      const room = pos < 1e-8 || bar - pos < 1e-8 ? bar : bar - pos
      if (group.length !== 3 || group.some((v) => v.triplet !== n.triplet) || group.reduce((sum, v) => sum + noteQuarters(v), 0) > room + 1e-8) return false
    }
    position += noteQuarters(n)
  }
  return true
}

function withSound(state: QueryState, midi: number | null): QueryState {
  if (midi === null) return state
  return { ...state, sound: { midi, seq: (state.sound?.seq ?? 0) + 1 } }
}

/** Indices of the triplet group `index` belongs to, or null. */
function groupOf(notes: EditorNote[], index: number): number[] | null {
  const g = notes[index]?.triplet
  if (g === undefined) return null
  return notes.flatMap((n, i) => (n.triplet === g ? [i] : []))
}

/** Selected range [lo, hi] (a single note when there is no anchor). */
export function selectionRange(state: Pick<QueryState, 'selected' | 'anchor'>): [number, number] | null {
  if (state.selected === null) return null
  const a = state.anchor ?? state.selected
  return [Math.min(a, state.selected), Math.max(a, state.selected)]
}

/**
 * Where the next entered pitch goes. Right after making a triplet: its open slot. On a triplet member that
 * isn't the last: overwrite the next member (as in MuseScore). Otherwise: a new note after the selection.
 */
function insert(state: QueryState, midi: number | null): QueryState {
  const range = selectionRange(state)
  const sel = range ? range[1] : null
  let fill: number | null = null
  let tripletEntry: Snapshot['tripletEntry'] = null
  if (state.tripletEntry) {
    const entry = state.tripletEntry
    fill = state.notes.flatMap((n, i) => (n.triplet === entry.group ? [i] : []))[entry.slot] ?? null
    if (fill !== null && entry.slot < 2) tripletEntry = { ...entry, slot: entry.slot + 1 }
  } else if (sel !== null) {
    const group = groupOf(state.notes, sel)
    if (group && sel !== group[2]) fill = sel + 1
  }
  if (fill !== null) {
    const notes = state.notes.map((n, i) => (i === fill ? { ...n, midi } : n))
    return withSound(commit(state, { notes, selected: fill, cursor: fill + 1, tripletEntry }), midi)
  }
  if (state.notes.length >= MAX_QUERY_NOTES) return state
  const at = sel === null ? 0 : sel + 1
  const note: EditorNote = { id: state.nextId, midi, value: state.value, dotted: state.dotted }
  const notes = [...state.notes.slice(0, at), note, ...state.notes.slice(at)]
  return withSound(commit(state, { notes, selected: at, cursor: at + 1, nextId: state.nextId + 1 }), midi)
}

function updateAt(state: QueryState, i: number, patch: Partial<EditorNote>): QueryState {
  const cur = state.notes[i]
  if (!cur) return state
  if (Object.entries(patch).every(([k, v]) => cur[k as keyof EditorNote] === v)) return state
  const notes = state.notes.map((n, j) => (j === i ? { ...n, ...patch } : n))
  return commit(state, { notes, selected: state.selected, anchor: state.anchor, cursor: state.cursor })
}

/** Apply `f` to every note in the selection; one undo step. */
function updateRange(state: QueryState, f: (n: EditorNote) => EditorNote): QueryState {
  const range = selectionRange(state)
  if (!range) return state
  let changed = false
  const notes = state.notes.map((n, i) => {
    if (i < range[0] || i > range[1]) return n
    const m = f(n)
    if (m !== n) changed = true
    return m
  })
  if (!changed) return state
  return commit(state, { notes, selected: state.selected, anchor: state.anchor, cursor: state.cursor })
}

/**
 * Remove notes lo..hi (widened to whole triplet groups). If closing the gap would push a later triplet across
 * a bar line, keep the time instead: plain notes become rests and each triplet becomes one rest as long as it.
 */
function removeRange(state: QueryState, lo: number, hi: number, selectAfter: 'prev' | 'next'): QueryState {
  const g1 = groupOf(state.notes, lo)
  const g2 = groupOf(state.notes, hi)
  if (g1) lo = g1[0]
  if (g2) hi = g2[2]
  const notes = [...state.notes.slice(0, lo), ...state.notes.slice(hi + 1)]
  const selected = notes.length === 0 ? null : selectAfter === 'prev' ? Math.max(0, lo - 1) : Math.min(lo, notes.length - 1)
  const removed = commit(state, { notes, selected, cursor: selected === null ? 0 : selected + 1 })
  if (removed !== state) return removed

  let nextId = state.nextId
  const kept: EditorNote[] = []
  for (let i = lo; i <= hi; i++) {
    const n = state.notes[i]
    if (n.triplet === undefined) kept.push({ ...n, midi: null })
    else if (state.notes[i - 1]?.triplet !== n.triplet) kept.push({ id: nextId++, midi: null, value: GROUP_VALUE[n.value] ?? n.value, dotted: false })
  }
  const rests = [...state.notes.slice(0, lo), ...kept, ...state.notes.slice(hi + 1)]
  return commit(state, { notes: rests, selected: lo, cursor: lo + 1, nextId })
}

/** Backspace / Delete. A pitched triplet member becomes a rest; a rest member removes its whole triplet. */
function deleteSelection(state: QueryState, selectAfter: 'prev' | 'next'): QueryState {
  const range = selectionRange(state)
  if (!range) return state
  const [lo, hi] = range
  if (lo === hi) {
    const n = state.notes[lo]
    if (n.triplet !== undefined && n.midi !== null) return updateAt(state, lo, { midi: null })
  }
  return removeRange(state, lo, hi, selectAfter)
}

/** True when more than one note is selected: only transposition and deletion apply then. */
export function hasRange(state: Pick<QueryState, 'selected' | 'anchor'>): boolean {
  return state.anchor !== null && state.selected !== null && state.anchor !== state.selected
}

/** The note pitch and length edits apply to and the staff highlights (null only when empty). */
export function editTarget(state: Pick<QueryState, 'notes' | 'selected'>): number | null {
  const i = state.selected
  return i !== null && i >= 0 && i < state.notes.length ? i : null
}

/** Mirror the selected note's duration and dot state in the toolbar. */
function syncToolbar(state: QueryState): QueryState {
  const i = editTarget(state)
  const n = i === null ? null : state.notes[i]
  if (!n || (state.value === n.value && state.dotted === n.dotted)) return state
  return { ...state, value: n.value, dotted: n.dotted }
}

/** The nearest pitched note before `index` (the reference for letter entry). */
export function previousPitch(notes: EditorNote[], index: number): number | null {
  for (let i = Math.min(index, notes.length) - 1; i >= 0; i--) {
    const m = notes[i].midi
    if (m !== null) return m
  }
  return null
}

function moveSelection(state: QueryState, to: number, extend: boolean | undefined): QueryState {
  if (state.selected === null) return state
  const i = Math.max(0, Math.min(state.notes.length - 1, to))
  const anchor = extend ? (state.anchor ?? state.selected) : null
  return { ...state, selected: i, anchor, cursor: i + 1, tripletEntry: null }
}

/**
 * Invariant: a note is always selected while there are notes, and the insertion point is right after it.
 * Edits leave the caret past the note they touched, so it becomes the selection.
 */
function normalize(state: QueryState): QueryState {
  const len = state.notes.length
  let selected: number | null = null
  if (len > 0) selected = Math.max(0, Math.min(len - 1, state.selected ?? state.cursor - 1))
  const cursor = selected === null ? 0 : selected + 1
  const anchor = state.anchor !== null && selected !== null && state.anchor !== selected && state.anchor < len ? state.anchor : null
  const next =
    selected === state.selected && cursor === state.cursor && anchor === state.anchor ? state : { ...state, selected, cursor, anchor }
  return syncToolbar(next)
}

export function queryReducer(state: QueryState, action: QueryAction): QueryState {
  const next = reduce(state, action)
  return next === state ? state : normalize(next)
}

function reduce(state: QueryState, action: QueryAction): QueryState {
  switch (action.type) {
    case 'makeTriplet': {
      if (hasRange(state) || !canMakeTriplet(state)) return state
      const group = state.nextId
      if (state.selected === null) {
        // Empty staff: three triplet rests of the current value; letters fill them from the first.
        const value = TRIPLET_OF[state.value]!
        const notes = [0, 1, 2].map((k) => ({ id: group + k, midi: null, value, dotted: false, triplet: group }))
        return commit(state, { notes, selected: 0, cursor: 1, nextId: group + 3, tripletEntry: { group, slot: 0 } })
      }
      // MuseScore Ctrl+3: the note keeps its pitch in the first slot, the other two start as rests.
      const at = state.selected
      const src = state.notes[at]
      const value = TRIPLET_OF[src.value]!
      const members = [0, 1, 2].map((k) => ({ id: group + k, midi: k === 0 ? src.midi : null, value, dotted: false, triplet: group }))
      const notes = [...state.notes.slice(0, at), ...members, ...state.notes.slice(at + 1)]
      const slot = src.midi === null ? 0 : 1
      return commit(state, { notes, selected: at, cursor: at + 1, nextId: group + 3, tripletEntry: { group, slot } })
    }
    case 'addNote':
    case 'insertNote':
      return insert(state, clampMidi(action.midi))
    case 'letter': {
      // Reference: the nearest pitch before where the note lands (a triplet slot, or right after the selection).
      const entry = state.tripletEntry
      const slot = entry ? state.notes.flatMap((n, i) => (n.triplet === entry.group ? [i] : []))[entry.slot] : undefined
      const target = slot ?? (selectionRange(state)?.[1] ?? -1) + 1
      const midi = letterToMidi(action.letter, state.keyFifths, previousPitch(state.notes, target))
      return insert(state, midi)
    }
    case 'addRest':
      return insert(state, null)
    case 'setPitch': {
      const midi = clampMidi(action.midi)
      return withSound(updateAt(state, action.index, { midi }), midi)
    }
    case 'transpose': {
      const next = updateRange(state, (n) => (n.midi === null ? n : { ...n, midi: clampMidi(n.midi + action.semitones) }))
      const i = editTarget(next)
      return next === state || i === null ? next : withSound(next, next.notes[i].midi)
    }
    case 'accidental': {
      const next = updateRange(state, (n) => (n.midi === null ? n : { ...n, midi: applyAccidental(n.midi, state.keyFifths, action.kind) }))
      const i = editTarget(next)
      return next === state || i === null ? next : withSound(next, next.notes[i].midi)
    }
    case 'backspace':
      return deleteSelection(state, 'prev')
    case 'delete':
      return deleteSelection(state, 'next')
    case 'deleteAt':
      return removeRange({ ...state, anchor: null }, action.index, action.index, 'prev')
    case 'clear':
      if (state.notes.length === 0) return state
      return commit(state, { notes: [], selected: null, cursor: 0 })
    case 'undo': {
      const prev = state.past[state.past.length - 1]
      if (!prev) return state
      return { ...state, ...prev, past: state.past.slice(0, -1), future: [snap(state), ...state.future] }
    }
    case 'redo': {
      const [next, ...rest] = state.future
      if (!next) return state
      return { ...state, ...next, past: [...state.past, snap(state)], future: rest }
    }
    case 'setDuration': {
      // Rhythm edits are for one note: not on a range, and triplet members keep their value.
      if (hasRange(state)) return state
      const s = { ...state, value: action.value }
      const i = editTarget(state)
      if (i === null) return s
      if (state.notes[i].triplet !== undefined) return state
      return updateAt(s, i, { value: action.value })
    }
    case 'toggleDot': {
      if (hasRange(state)) return state
      const i = editTarget(state)
      if (i === null) return { ...state, dotted: !state.dotted }
      if (state.notes[i].triplet !== undefined) return state
      const dotted = !state.notes[i].dotted
      return updateAt({ ...state, dotted }, i, { dotted })
    }
    case 'select':
      if (!state.notes[action.index]) return state
      return moveSelection(state, action.index, action.extend)
    case 'moveLeft':
      return moveSelection(state, (state.selected ?? 0) - 1, action.extend)
    case 'moveRight':
      return moveSelection(state, (state.selected ?? 0) + 1, action.extend)
    case 'moveTo':
      return moveSelection(state, action.to === 'start' ? 0 : state.notes.length - 1, action.extend)
    case 'selectAll':
      if (state.notes.length < 2) return state
      return { ...state, anchor: 0, selected: state.notes.length - 1, tripletEntry: null }
    case 'escape':
      if (state.tripletEntry) return { ...state, tripletEntry: null }
      return state.anchor !== null ? { ...state, anchor: null } : state
    case 'setKey':
      return { ...state, keyFifths: Math.max(-7, Math.min(7, Math.round(action.fifths))) }
    case 'setTimeSig':
      return tripletsFit(state.notes, action.timeSig) ? { ...state, timeSig: action.timeSig } : state
    case 'setClef':
      return { ...state, clef: action.clef }
    case 'load': {
      let id = state.nextId
      const notes = action.notes
        .slice(0, MAX_QUERY_NOTES)
        .map((n) => ({ id: id++, midi: n.midi, value: n.value, dotted: !!n.dotted }))
      return { ...commit(state, { notes, selected: null, cursor: notes.length }), nextId: id }
    }
  }
}

export function canUndo(s: QueryState): boolean {
  return s.past.length > 0
}

export function canRedo(s: QueryState): boolean {
  return s.future.length > 0
}

export function noteQuarters(n: EditorNote): number {
  return durationQuarters(n.value, n.dotted) * (n.triplet !== undefined ? 2 / 3 : 1)
}

/**
 * T works on an undotted whole, half, quarter or eighth note or rest that isn't already in a triplet
 * (on an empty staff: the current value). The new group must not cross a bar line.
 */
export function canMakeTriplet(s: QueryState): boolean {
  if (hasRange(s)) return false
  if (s.selected === null) return TRIPLET_OF[s.value] !== undefined && !s.dotted
  const n = s.notes[s.selected]
  if (!n || n.triplet !== undefined || n.dotted || !TRIPLET_OF[n.value] || s.notes.length + 2 > MAX_QUERY_NOTES) return false
  const value = TRIPLET_OF[n.value]!
  const members = [0, 1, 2].map((k) => ({ id: -1 - k, midi: null, value, dotted: false, triplet: -1 }))
  return tripletsFit([...s.notes.slice(0, s.selected), ...members, ...s.notes.slice(s.selected + 1)], s.timeSig)
}

/** The notes as sent to POST /api/search. */
export function toQueryNotes(notes: EditorNote[]): QueryNote[] {
  return notes.map((n) => ({ midi: n.midi, duration: noteQuarters(n) }))
}

export function pitchedCount(notes: EditorNote[]): number {
  return notes.filter((n) => n.midi !== null).length
}
