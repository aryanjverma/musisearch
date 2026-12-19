import type { QueryNote, TimeSig } from '../api/types'
import { durationQuarters, type DurationName } from '../lib/music'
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
}

export type ClefSetting = 'auto' | 'treble' | 'bass'

interface Snapshot {
  notes: EditorNote[]
  /** Selected note (blue). Pitch input replaces its pitch. */
  selected: number | null
  /** Input caret: insertion point between notes, 0..notes.length. */
  cursor: number
}

export interface QueryState extends Snapshot {
  /** Note value used for the next note entered */
  value: DurationName
  dotted: boolean
  /** MuseScore-style note-input mode (N): clicking the staff and letter keys add notes at the caret. */
  inputMode: boolean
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
  /** Piano key: replaces the selected note's pitch, otherwise inserts at the caret. */
  | { type: 'addNote'; midi: number }
  /** Always inserts at the caret (staff click in note-input mode). */
  | { type: 'insertNote'; midi: number }
  /** Letter key (0..6 = C..B): replaces the selected pitch, otherwise inserts at the caret and enters note-input mode. */
  | { type: 'letter'; letter: number }
  /** Rest: replaces the selected note, otherwise inserts at the caret. */
  | { type: 'addRest' }
  | { type: 'setPitch'; index: number; midi: number }
  /** Selected note, or the note before the caret. */
  | { type: 'transpose'; semitones: number }
  | { type: 'accidental'; kind: AccidentalKind }
  /** Selected note, or the note before the caret. */
  | { type: 'backspace' }
  /** Selected note, or the note after the caret (the last one at the end). */
  | { type: 'delete' }
  | { type: 'deleteAt'; index: number }
  | { type: 'clear' }
  | { type: 'undo' }
  | { type: 'redo' }
  | { type: 'setDuration'; value: DurationName }
  | { type: 'toggleDot' }
  | { type: 'select'; index: number | null }
  | { type: 'setCursor'; index: number }
  | { type: 'moveLeft' }
  | { type: 'moveRight' }
  | { type: 'toggleInputMode' }
  | { type: 'setInputMode'; on: boolean }
  /** Esc: leave note-input mode, or clear the selection. */
  | { type: 'escape' }
  | { type: 'setKey'; fifths: number }
  | { type: 'setTimeSig'; timeSig: TimeSig }
  | { type: 'setClef'; clef: ClefSetting }
  | { type: 'load'; notes: { midi: number | null; value: DurationName; dotted?: boolean }[] }

export const initialQueryState: QueryState = {
  notes: [],
  selected: null,
  cursor: 0,
  value: 'quarter',
  dotted: false,
  inputMode: false,
  keyFifths: 0,
  timeSig: { beats: 4, beatType: 4 },
  clef: 'auto',
  sound: null,
  past: [],
  future: [],
  nextId: 1,
}

const snap = (s: QueryState): Snapshot => ({ notes: s.notes, selected: s.selected, cursor: s.cursor })

/** Apply an undoable edit: push the current notes/selection/caret onto the history. */
function commit(state: QueryState, next: Partial<QueryState> & Snapshot): QueryState {
  const past = [...state.past, snap(state)]
  if (past.length > HISTORY_LIMIT) past.shift()
  return { ...state, ...next, past, future: [] }
}

function withSound(state: QueryState, midi: number | null): QueryState {
  if (midi === null) return state
  return { ...state, sound: { midi, seq: (state.sound?.seq ?? 0) + 1 } }
}

/** Insert at the caret, clearing any selection; the caret moves past the new note. */
function insert(state: QueryState, midi: number | null): QueryState {
  if (state.notes.length >= MAX_QUERY_NOTES) return state
  const note: EditorNote = { id: state.nextId, midi, value: state.value, dotted: state.dotted }
  const at = Math.max(0, Math.min(state.notes.length, state.cursor))
  const notes = [...state.notes.slice(0, at), note, ...state.notes.slice(at)]
  return withSound(commit(state, { notes, selected: null, cursor: at + 1, nextId: state.nextId + 1 }), midi)
}

function updateAt(state: QueryState, i: number, patch: Partial<EditorNote>): QueryState {
  const cur = state.notes[i]
  if (!cur) return state
  if (Object.entries(patch).every(([k, v]) => cur[k as keyof EditorNote] === v)) return state
  const notes = state.notes.map((n, j) => (j === i ? { ...n, ...patch } : n))
  return commit(state, { notes, selected: state.selected, cursor: state.cursor })
}

function removeAt(state: QueryState, index: number, selectAfter: 'prev' | 'next' | 'none'): QueryState {
  if (index < 0 || index >= state.notes.length) return state
  const notes = state.notes.filter((_, i) => i !== index)
  let selected: number | null = null
  if (state.selected !== null && notes.length > 0) {
    if (state.selected === index) {
      if (selectAfter === 'prev') selected = index > 0 ? index - 1 : null
      else if (selectAfter === 'next') selected = index < notes.length ? index : notes.length - 1
    } else selected = state.selected > index ? state.selected - 1 : state.selected
  }
  const cursor = selected !== null ? selected + 1 : state.cursor > index ? state.cursor - 1 : state.cursor
  const next = commit(state, { notes, selected, cursor: Math.min(cursor, notes.length) })
  return selected !== null ? syncToolbar(next) : next
}

/** The note pitch edits apply to: the selection, else the note just before the caret. */
export function editTarget(state: Pick<QueryState, 'notes' | 'selected' | 'cursor'>): number | null {
  if (state.selected !== null) return state.selected
  const i = state.cursor - 1
  return i >= 0 && i < state.notes.length ? i : null
}

/** The note highlighted in blue on the staff (and targeted by dot toggles): the selection, or in note-input mode the edit target. */
export function highlightTarget(state: Pick<QueryState, 'notes' | 'selected' | 'cursor' | 'inputMode'>): number | null {
  return state.inputMode ? editTarget(state) : state.selected
}

/** Mirror the highlighted note's duration and dot state in the toolbar. */
function syncToolbar(state: QueryState): QueryState {
  const i = highlightTarget(state)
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

function selectIndex(state: QueryState, i: number): QueryState {
  const n = state.notes[i]
  return { ...state, selected: i, cursor: i + 1, value: n.value, dotted: n.dotted }
}

export function queryReducer(state: QueryState, action: QueryAction): QueryState {
  switch (action.type) {
    case 'addNote': {
      const midi = clampMidi(action.midi)
      if (state.selected !== null) return withSound(updateAt(state, state.selected, { midi }), midi)
      return insert(state, midi)
    }
    case 'insertNote':
      return insert({ ...state, selected: null }, clampMidi(action.midi))
    case 'letter': {
      if (state.selected !== null) {
        const own = state.notes[state.selected].midi
        const ref = own ?? previousPitch(state.notes, state.selected)
        const midi = letterToMidi(action.letter, state.keyFifths, ref)
        return withSound(updateAt(state, state.selected, { midi }), midi)
      }
      const midi = letterToMidi(action.letter, state.keyFifths, previousPitch(state.notes, state.cursor))
      return insert({ ...state, inputMode: true }, midi)
    }
    case 'addRest':
      if (state.selected !== null) return updateAt(state, state.selected, { midi: null })
      return insert(state, null)
    case 'setPitch': {
      const midi = clampMidi(action.midi)
      return withSound(updateAt(state, action.index, { midi }), midi)
    }
    case 'transpose': {
      const i = editTarget(state)
      const m = i === null ? null : state.notes[i].midi
      if (i === null || m === null) return state
      const midi = clampMidi(m + action.semitones)
      return withSound(updateAt(state, i, { midi }), midi)
    }
    case 'accidental': {
      const i = editTarget(state)
      const m = i === null ? null : state.notes[i].midi
      if (i === null || m === null) return state
      const midi = applyAccidental(m, state.keyFifths, action.kind)
      return withSound(updateAt(state, i, { midi }), midi)
    }
    case 'backspace':
      if (state.selected !== null) return removeAt(state, state.selected, 'prev')
      return removeAt(state, state.cursor - 1, 'none')
    case 'delete':
      if (state.selected !== null) return removeAt(state, state.selected, 'next')
      return removeAt(state, state.cursor < state.notes.length ? state.cursor : state.cursor - 1, 'none')
    case 'deleteAt':
      return removeAt(state, action.index, 'none')
    case 'clear':
      if (state.notes.length === 0) return state
      return commit(state, { notes: [], selected: null, cursor: 0 })
    case 'undo': {
      const prev = state.past[state.past.length - 1]
      if (!prev) return state
      return syncToolbar({ ...state, ...prev, past: state.past.slice(0, -1), future: [snap(state), ...state.future] })
    }
    case 'redo': {
      const [next, ...rest] = state.future
      if (!next) return state
      return syncToolbar({ ...state, ...next, past: [...state.past, snap(state)], future: rest })
    }
    case 'setDuration': {
      // Sets the value for the next note; with a note selected it also changes that note (undoable).
      const s = { ...state, value: action.value }
      if (state.selected === null) return s
      return updateAt(s, state.selected, { value: action.value })
    }
    case 'toggleDot': {
      // Dot sticks for following notes (like MuseScore). When a note is selected, or targeted in note-input mode,
      // toggle its dot too (undoable) and carry that state forward.
      const i = highlightTarget(state)
      if (i !== null) {
        const dotted = !state.notes[i].dotted
        return updateAt({ ...state, dotted }, i, { dotted })
      }
      return { ...state, dotted: !state.dotted }
    }
    case 'select': {
      const index = action.index
      if (index === null || index < 0 || index >= state.notes.length) return { ...state, selected: null }
      return selectIndex(state, index)
    }
    case 'setCursor':
      return syncToolbar({ ...state, selected: null, cursor: Math.max(0, Math.min(state.notes.length, action.index)) })
    case 'moveLeft': {
      if (state.selected !== null) return selectIndex(state, Math.max(0, state.selected - 1))
      return syncToolbar({ ...state, cursor: Math.max(0, state.cursor - 1) })
    }
    case 'moveRight': {
      if (state.selected !== null) {
        if (state.selected >= state.notes.length - 1) return syncToolbar({ ...state, selected: null, cursor: state.notes.length })
        return selectIndex(state, state.selected + 1)
      }
      return syncToolbar({ ...state, cursor: Math.min(state.notes.length, state.cursor + 1) })
    }
    case 'toggleInputMode':
      return state.inputMode
        ? { ...state, inputMode: false }
        : syncToolbar({ ...state, inputMode: true, selected: null })
    case 'setInputMode':
      if (state.inputMode === action.on) return state
      return action.on
        ? syncToolbar({ ...state, inputMode: true, selected: null })
        : { ...state, inputMode: false }
    case 'escape':
      if (state.inputMode) return { ...state, inputMode: false }
      return state.selected === null ? state : { ...state, selected: null }
    case 'setKey':
      return { ...state, keyFifths: Math.max(-7, Math.min(7, Math.round(action.fifths))) }
    case 'setTimeSig':
      return { ...state, timeSig: action.timeSig }
    case 'setClef':
      return { ...state, clef: action.clef }
    case 'load': {
      let id = state.nextId
      const notes = action.notes
        .slice(0, MAX_QUERY_NOTES)
        .map((n) => ({ id: id++, midi: n.midi, value: n.value, dotted: !!n.dotted }))
      return syncToolbar({ ...commit(state, { notes, selected: null, cursor: notes.length }), nextId: id })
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
  return durationQuarters(n.value, n.dotted)
}

/** The notes as sent to POST /api/search. */
export function toQueryNotes(notes: EditorNote[]): QueryNote[] {
  return notes.map((n) => ({ midi: n.midi, duration: noteQuarters(n) }))
}

export function pitchedCount(notes: EditorNote[]): number {
  return notes.filter((n) => n.midi !== null).length
}
