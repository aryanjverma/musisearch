import { describe, expect, it } from 'vitest'
import { layoutMeasures } from '../lib/notation'
import {
  canRedo,
  canUndo,
  editTarget,
  initialQueryState,
  MAX_QUERY_NOTES,
  pitchedCount,
  queryReducer,
  toQueryNotes,
  type QueryAction,
  type QueryState,
} from './queryReducer'

const run = (actions: QueryAction[], start: QueryState = initialQueryState) => actions.reduce(queryReducer, start)
const midis = (s: QueryState) => s.notes.map((n) => n.midi)
const add = (...ms: number[]) => ms.map((midi) => ({ type: 'addNote', midi }) as QueryAction)

describe('queryReducer', () => {
  it('adds notes after the selected one; numbers and the dot change the selected note', () => {
    const s = run([
      { type: 'addNote', midi: 60 },
      { type: 'addNote', midi: 62 },
      { type: 'setDuration', value: 'eighth' },
      { type: 'toggleDot' },
      { type: 'addRest' },
    ])
    expect(midis(s)).toEqual([60, 62, null])
    expect(s.selected).toBe(2)
    expect(s.cursor).toBe(3)
    expect(s.notes[0]).toMatchObject({ value: 'quarter', dotted: false })
    expect(s.notes[1]).toMatchObject({ value: 'eighth', dotted: true })
    // new notes copy the selected note's length
    expect(s.notes[2]).toMatchObject({ value: 'eighth', dotted: true })
    expect(toQueryNotes(s.notes)).toEqual([
      { midi: 60, duration: 1 },
      { midi: 62, duration: 0.75 },
      { midi: null, duration: 0.75 },
    ])
    expect(pitchedCount(s.notes)).toBe(2)
    expect(new Set(s.notes.map((n) => n.id)).size).toBe(3)
  })

  it('supports 32nd and 64th notes', () => {
    const s = run([...add(60), { type: 'setDuration', value: 'sixtyFourth' }, ...add(62), { type: 'setDuration', value: 'thirtySecond' }, { type: 'toggleDot' }])
    expect(toQueryNotes(s.notes).map((n) => n.duration)).toEqual([0.0625, 0.1875])
  })

  it('always keeps a note selected and inserts right after it', () => {
    expect(initialQueryState.selected).toBeNull()
    let s = run(add(60, 64, 67))
    expect(s.selected).toBe(2)
    s = run([{ type: 'moveLeft' }, { type: 'moveLeft' }], s)
    expect(s.selected).toBe(0)
    expect(s.cursor).toBe(1)
    s = run(add(62), s)
    expect(midis(s)).toEqual([60, 62, 64, 67])
    expect(s.selected).toBe(1)
    // staff clicks, letters and rests insert too (never replace)
    s = run([{ type: 'insertNote', midi: 63 }, { type: 'addRest' }], s)
    expect(midis(s)).toEqual([60, 62, 63, null, 64, 67])
    expect(s.selected).toBe(3)
    // movement clamps to the notes
    expect(run([{ type: 'moveLeft' }, { type: 'moveLeft' }, { type: 'moveLeft' }, { type: 'moveLeft' }], s).selected).toBe(0)
    expect(run([{ type: 'moveRight' }, { type: 'moveRight' }, { type: 'moveRight' }], s).selected).toBe(5)
  })

  it('enters letters at the nearest octave to the selected note', () => {
    let s = run([{ type: 'letter', letter: 0 }]) // C -> C4 with no reference
    expect(midis(s)).toEqual([60])
    s = run(
      [
        { type: 'letter', letter: 4 }, // G: G3 is 3 steps away, G4 4 -> G3
        { type: 'letter', letter: 2 }, // E from G3: E3 (2 down)
        { type: 'letter', letter: 1 }, // D3
      ],
      s,
    )
    expect(midis(s)).toEqual([60, 55, 52, 50])
    // key signature applied: F in D major is F#
    s = run([{ type: 'setKey', fifths: 2 }, { type: 'letter', letter: 3 }], s)
    expect(midis(s)[4]).toBe(54) // F#3, near D3
    // reference is the selected note, not the last one
    s = run([...add(72, 48), { type: 'select', index: 0 }, { type: 'letter', letter: 1 }])
    expect(midis(s)).toEqual([72, 74, 48]) // D5 next to C5
  })

  it('deletes the selected note and selects a neighbour', () => {
    let s = run(add(60, 62, 64, 65))
    s = queryReducer(s, { type: 'backspace' })
    expect(midis(s)).toEqual([60, 62, 64])
    expect(s.selected).toBe(2)
    s = run([{ type: 'select', index: 1 }, { type: 'delete' }], s)
    expect(midis(s)).toEqual([60, 64])
    expect(s.selected).toBe(1)
    s = run([{ type: 'select', index: 0 }, { type: 'backspace' }], s)
    expect(midis(s)).toEqual([64])
    expect(s.selected).toBe(0)
    s = queryReducer(s, { type: 'deleteAt', index: 0 })
    expect(midis(s)).toEqual([])
    expect(s.selected).toBeNull()
    expect(s.cursor).toBe(0)
    expect(queryReducer(initialQueryState, { type: 'backspace' })).toBe(initialQueryState)
    expect(queryReducer(initialQueryState, { type: 'delete' })).toBe(initialQueryState)
  })

  it('selection picks up the note length for following notes', () => {
    let s = run([...add(60), { type: 'setDuration', value: 'sixteenth' }, ...add(62), { type: 'setDuration', value: 'whole' }])
    s = queryReducer(s, { type: 'select', index: 0 })
    expect(s.value).toBe('sixteenth')
    s = queryReducer(s, { type: 'select', index: 0 }) // clicking again keeps it selected (for dragging)
    expect(s.selected).toBe(0)
    s = run(add(61), s)
    expect(s.notes[1]).toMatchObject({ midi: 61, value: 'sixteenth' })
    s = run([{ type: 'moveRight' }], s)
    expect(s.selected).toBe(2)
    expect(s.value).toBe('whole')
  })

  it('Esc only stops triplet entry', () => {
    const s = run(add(60))
    expect(queryReducer(s, { type: 'escape' })).toBe(s)
  })

  it('undoes and redoes edits, restoring the selection', () => {
    let s = run(add(60, 62, 64))
    expect(canUndo(s)).toBe(true)
    expect(canRedo(s)).toBe(false)
    s = run([{ type: 'undo' }, { type: 'undo' }], s)
    expect(midis(s)).toEqual([60])
    expect(s.selected).toBe(0)
    expect(canRedo(s)).toBe(true)
    s = queryReducer(s, { type: 'redo' })
    expect(midis(s)).toEqual([60, 62])
    expect(s.selected).toBe(1)
    // A new edit clears the redo stack.
    s = queryReducer(s, { type: 'addNote', midi: 67 })
    expect(midis(s)).toEqual([60, 62, 67])
    expect(canRedo(s)).toBe(false)
    expect(queryReducer(s, { type: 'redo' })).toBe(s)

    s = run([{ type: 'select', index: 0 }, { type: 'setPitch', index: 0, midi: 59 }, { type: 'select', index: 2 }], s)
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([60, 62, 67])
    expect(s.selected).toBe(0)
  })

  it('undoes clear, delete, insert-in-the-middle and duration changes', () => {
    let s = run([...add(60, 62), { type: 'clear' }])
    expect(s.notes).toEqual([])
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([60, 62])
    s = run([{ type: 'select', index: 0 }, ...add(61)], s)
    expect(midis(s)).toEqual([60, 61, 62])
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([60, 62])
    expect(s.selected).toBe(0)
    s = run([{ type: 'select', index: 1 }, { type: 'setDuration', value: 'half' }], s)
    expect(s.notes[1].value).toBe('half')
    s = queryReducer(s, { type: 'undo' })
    expect(s.notes[1].value).toBe('quarter')
  })

  it('does not record history for non-edits', () => {
    const s = run([
      { type: 'setDuration', value: 'half' },
      { type: 'toggleDot' },
      { type: 'setKey', fifths: -3 },
      { type: 'setTimeSig', timeSig: { beats: 3, beatType: 4 } },
      { type: 'setClef', clef: 'bass' },
      { type: 'moveLeft' },
      { type: 'escape' },
    ])
    expect(canUndo(s)).toBe(false)
    expect(s.keyFifths).toBe(-3)
    // on an empty staff, length and dot apply to the first note
    expect(run(add(60), s).notes[0]).toMatchObject({ value: 'half', dotted: true })
    // Setting a pitch to the same value is a no-op.
    const t = run(add(60))
    expect(queryReducer(t, { type: 'setPitch', index: 0, midi: 60 }).past).toBe(t.past)
  })

  it('toolbar mirrors the selected note after undo and selection changes', () => {
    let s = run([...add(60), { type: 'setDuration', value: 'half' }, ...add(62), { type: 'setDuration', value: 'eighth' }, { type: 'toggleDot' }])
    expect(editTarget(s)).toBe(1)
    expect(s.value).toBe('eighth')
    expect(s.dotted).toBe(true)
    s = queryReducer(s, { type: 'moveLeft' })
    expect(s.value).toBe('half')
    expect(s.dotted).toBe(false)
    s = run([{ type: 'moveRight' }, { type: 'undo' }], s)
    expect(s.notes[1].dotted).toBe(false)
    expect(s.dotted).toBe(false)
  })

  it('transposes the selected note', () => {
    let s = run([...add(60, 62), { type: 'transpose', semitones: 1 }])
    expect(midis(s)).toEqual([60, 63])
    s = run([{ type: 'select', index: 0 }, { type: 'transpose', semitones: -12 }], s)
    expect(midis(s)).toEqual([48, 63])
    expect(s.sound?.midi).toBe(48)
    expect(editTarget(s)).toBe(0)
    // rests can't be transposed
    const r = run([{ type: 'addRest' }])
    expect(queryReducer(r, { type: 'transpose', semitones: 1 })).toBe(r)
  })

  it('applies accidentals in the key', () => {
    let s = run([...add(65), { type: 'accidental', kind: 'sharp' }])
    expect(midis(s)).toEqual([66])
    s = queryReducer(s, { type: 'accidental', kind: 'natural' })
    expect(midis(s)).toEqual([65])
    s = queryReducer(s, { type: 'accidental', kind: 'flat' })
    expect(midis(s)).toEqual([64]) // F♭ sounds as E
  })

  it('changes the selected note duration and dot', () => {
    let s = run([...add(60, 62), { type: 'select', index: 0 }])
    s = run([{ type: 'setDuration', value: 'half' }, { type: 'toggleDot' }], s)
    expect(s.notes[0]).toMatchObject({ value: 'half', dotted: true })
    expect(s.notes[1]).toMatchObject({ value: 'quarter', dotted: false })
    expect(toQueryNotes(s.notes)[0].duration).toBe(3)
  })

  it('caps the query length', () => {
    const s = run(Array.from({ length: MAX_QUERY_NOTES + 5 }, () => ({ type: 'addNote', midi: 60 }) as QueryAction))
    expect(s.notes).toHaveLength(MAX_QUERY_NOTES)
  })

  it('loads an example as one undoable step, caret at the end', () => {
    let s = run([
      { type: 'addNote', midi: 50 },
      { type: 'load', notes: [{ midi: 60, value: 'half' }, { midi: null, value: 'eighth', dotted: true }] },
    ])
    expect(toQueryNotes(s.notes)).toEqual([
      { midi: 60, duration: 2 },
      { midi: null, duration: 0.75 },
    ])
    expect(s.cursor).toBe(2)
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([50])
  })

  it('toggles dots on a selected note or rest with undo', () => {
    let s = run([...add(60), { type: 'addRest' }, { type: 'select', index: 0 }])
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.notes[0].dotted).toBe(true)
    expect(s.dotted).toBe(true)
    expect(toQueryNotes(s.notes)[0].duration).toBe(1.5)
    s = queryReducer(s, { type: 'undo' })
    expect(s.notes[0].dotted).toBe(false)
    expect(s.dotted).toBe(false)
    s = queryReducer(s, { type: 'redo' })
    expect(s.notes[0].dotted).toBe(true)
    expect(s.dotted).toBe(true)

    // Selected rest can also be dotted and un-dotted.
    s = queryReducer(s, { type: 'select', index: 1 })
    expect(s.dotted).toBe(false)
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.notes[1]).toMatchObject({ midi: null, dotted: true })
    expect(toQueryNotes(s.notes)[1].duration).toBe(1.5)
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.notes[1].dotted).toBe(false)
  })

  it('re-layouts bar lines and ties when toggling a dot', () => {
    const fourFour = { beats: 4, beatType: 4 }
    let s = run([{ type: 'setDuration', value: 'half' }, ...add(60), { type: 'setDuration', value: 'half' }, ...add(62)])
    let ms = layoutMeasures(toQueryNotes(s.notes).map((n) => ({ midi: n.midi, quarters: n.duration })), fourFour, 0)
    expect(ms).toHaveLength(1)
    expect(ms[0].complete).toBe(true)

    // Dot the first half note (2 -> 3 quarters): the second half note now ties across the bar line.
    s = run([{ type: 'select', index: 0 }, { type: 'toggleDot' }], s)
    ms = layoutMeasures(toQueryNotes(s.notes).map((n) => ({ midi: n.midi, quarters: n.duration })), fourFour, 0)
    expect(ms).toHaveLength(2)
    expect(ms[0].pieces[1].tieStart).toBe(true)
    expect(ms[1].pieces[0].tieStop).toBe(true)
  })

  it('a range selection allows only transposition and deletion, not rhythm changes', () => {
    let s = run([...add(60, 62, 64), { type: 'moveLeft', extend: true }])
    expect(s.anchor).toBe(2)
    expect(s.selected).toBe(1)
    for (const a of [{ type: 'setDuration', value: 'half' }, { type: 'toggleDot' }, { type: 'makeTriplet' }] as QueryAction[]) {
      expect(queryReducer(s, a)).toBe(s)
    }
    s = queryReducer(s, { type: 'transpose', semitones: 2 })
    expect(midis(s)).toEqual([60, 64, 66])
    expect(s.anchor).toBe(2) // range stays selected
    s = queryReducer(s, { type: 'backspace' })
    expect(midis(s)).toEqual([60])
    expect(s.selected).toBe(0)
    expect(s.anchor).toBeNull()
  })
})
