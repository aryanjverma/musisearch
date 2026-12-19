import { describe, expect, it } from 'vitest'
import { layoutMeasures } from '../lib/notation'
import {
  canRedo,
  canUndo,
  editTarget,
  highlightTarget,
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
  it('adds notes and rests with the current duration, moving the caret', () => {
    const s = run([
      { type: 'addNote', midi: 60 },
      { type: 'setDuration', value: 'eighth' },
      { type: 'toggleDot' },
      { type: 'addNote', midi: 62 },
      { type: 'addRest' },
    ])
    expect(midis(s)).toEqual([60, 62, null])
    expect(s.cursor).toBe(3)
    expect(s.notes[0]).toMatchObject({ value: 'quarter', dotted: false })
    expect(s.notes[1]).toMatchObject({ value: 'eighth', dotted: true })
    expect(toQueryNotes(s.notes)).toEqual([
      { midi: 60, duration: 1 },
      { midi: 62, duration: 0.75 },
      { midi: null, duration: 0.75 },
    ])
    expect(pitchedCount(s.notes)).toBe(2)
    expect(new Set(s.notes.map((n) => n.id)).size).toBe(3)
  })

  it('supports 32nd and 64th notes', () => {
    const s = run([{ type: 'setDuration', value: 'sixtyFourth' }, ...add(60), { type: 'setDuration', value: 'thirtySecond' }, { type: 'toggleDot' }, ...add(62)])
    expect(toQueryNotes(s.notes).map((n) => n.duration)).toEqual([0.0625, 0.1875])
  })

  it('inserts at the caret', () => {
    let s = run([...add(60, 64, 67), { type: 'moveLeft' }, { type: 'moveLeft' }])
    expect(s.cursor).toBe(1)
    s = run(add(62), s)
    expect(midis(s)).toEqual([60, 62, 64, 67])
    expect(s.cursor).toBe(2)
    s = run([{ type: 'setCursor', index: 0 }, { type: 'insertNote', midi: 59 }], s)
    expect(midis(s)).toEqual([59, 60, 62, 64, 67])
    expect(s.cursor).toBe(1)
    // caret is clamped
    expect(queryReducer(s, { type: 'setCursor', index: 99 }).cursor).toBe(5)
    expect(run([{ type: 'moveLeft' }, { type: 'moveLeft' }, { type: 'moveLeft' }], s).cursor).toBe(0)
  })

  it('replaces the selected pitch instead of inserting', () => {
    let s = run([...add(60, 64, 67), { type: 'select', index: 1 }])
    expect(s.cursor).toBe(2)
    s = run(add(65), s)
    expect(midis(s)).toEqual([60, 65, 67])
    expect(s.selected).toBe(1)
    s = run([{ type: 'addRest' }], s)
    expect(midis(s)).toEqual([60, null, 67])
    // a staff click in input mode always inserts at the caret
    s = run([{ type: 'insertNote', midi: 62 }], s)
    expect(midis(s)).toEqual([60, null, 62, 67])
    expect(s.selected).toBeNull()
  })

  it('enters letters at the nearest octave and enters note-input mode', () => {
    let s = run([{ type: 'letter', letter: 0 }]) // C -> C4 with no reference
    expect(midis(s)).toEqual([60])
    expect(s.inputMode).toBe(true)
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
  })

  it('letters replace a selected pitch near its own octave', () => {
    const s = run([...add(72, 60), { type: 'select', index: 0 }, { type: 'letter', letter: 1 }])
    expect(midis(s)).toEqual([74, 60]) // D5 next to C5
  })

  it('transposes the selected note, or the note before the caret', () => {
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

  it('deletes around the caret or the selection', () => {
    let s = run(add(60, 62, 64, 65))
    s = queryReducer(s, { type: 'backspace' })
    expect(midis(s)).toEqual([60, 62, 64])
    expect(s.cursor).toBe(3)
    s = run([{ type: 'setCursor', index: 1 }, { type: 'delete' }], s)
    expect(midis(s)).toEqual([60, 64])
    expect(s.cursor).toBe(1)
    s = run([{ type: 'select', index: 1 }, { type: 'backspace' }], s)
    expect(midis(s)).toEqual([60])
    expect(s.selected).toBe(0)
    s = queryReducer(s, { type: 'deleteAt', index: 0 })
    expect(midis(s)).toEqual([])
    expect(s.cursor).toBe(0)
    expect(queryReducer(initialQueryState, { type: 'backspace' })).toBe(initialQueryState)
    expect(queryReducer(initialQueryState, { type: 'delete' })).toBe(initialQueryState)
  })

  it('changes the selected note duration and dot', () => {
    let s = run([...add(60, 62), { type: 'select', index: 0 }])
    s = run([{ type: 'setDuration', value: 'half' }, { type: 'toggleDot' }], s)
    expect(s.notes[0]).toMatchObject({ value: 'half', dotted: true })
    expect(s.notes[1]).toMatchObject({ value: 'quarter', dotted: false })
    expect(toQueryNotes(s.notes)[0].duration).toBe(3)
  })

  it('selection follows Left/Right and picks up the note duration', () => {
    let s = run([{ type: 'setDuration', value: 'sixteenth' }, ...add(60), { type: 'setDuration', value: 'whole' }, ...add(62)])
    s = queryReducer(s, { type: 'select', index: 0 })
    expect(s.value).toBe('sixteenth')
    s = queryReducer(s, { type: 'select', index: 0 }) // clicking again keeps it selected (for dragging)
    expect(s.selected).toBe(0)
    s = queryReducer(s, { type: 'moveRight' })
    expect(s.selected).toBe(1)
    expect(s.value).toBe('whole')
    s = queryReducer(s, { type: 'moveRight' }) // past the end: caret after the last note
    expect(s.selected).toBeNull()
    expect(s.cursor).toBe(2)
  })

  it('N toggles note-input mode; Esc leaves it, then deselects', () => {
    let s = run([...add(60), { type: 'select', index: 0 }, { type: 'setInputMode', on: false }])
    s = queryReducer(s, { type: 'toggleInputMode' })
    expect(s.inputMode).toBe(true)
    expect(s.selected).toBeNull()
    s = run([{ type: 'select', index: 0 }, { type: 'escape' }], s)
    expect(s.inputMode).toBe(false)
    expect(s.selected).toBe(0)
    s = queryReducer(s, { type: 'escape' })
    expect(s.selected).toBeNull()
  })

  it('undoes and redoes edits, restoring the caret and selection', () => {
    let s = run(add(60, 62, 64))
    expect(canUndo(s)).toBe(true)
    expect(canRedo(s)).toBe(false)
    s = run([{ type: 'undo' }, { type: 'undo' }], s)
    expect(midis(s)).toEqual([60])
    expect(s.cursor).toBe(1)
    expect(canRedo(s)).toBe(true)
    s = queryReducer(s, { type: 'redo' })
    expect(midis(s)).toEqual([60, 62])
    expect(s.cursor).toBe(2)
    // A new edit clears the redo stack.
    s = queryReducer(s, { type: 'addNote', midi: 67 })
    expect(midis(s)).toEqual([60, 62, 67])
    expect(canRedo(s)).toBe(false)
    expect(queryReducer(s, { type: 'redo' })).toBe(s)

    s = run([{ type: 'select', index: 0 }, { type: 'setPitch', index: 0, midi: 59 }, { type: 'select', index: null }], s)
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([60, 62, 67])
    expect(s.selected).toBe(0)
  })

  it('undoes clear, delete, insert-in-the-middle and duration changes', () => {
    let s = run([...add(60, 62), { type: 'clear' }])
    expect(s.notes).toEqual([])
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([60, 62])
    s = run([{ type: 'setCursor', index: 1 }, ...add(61)], s)
    expect(midis(s)).toEqual([60, 61, 62])
    s = queryReducer(s, { type: 'undo' })
    expect(midis(s)).toEqual([60, 62])
    expect(s.cursor).toBe(1)
    s = run([{ type: 'select', index: 1 }, { type: 'setDuration', value: 'half' }], s)
    expect(s.notes[1].value).toBe('half')
    s = queryReducer(s, { type: 'undo' })
    expect(s.notes[1].value).toBe('quarter')
  })

  it('does not record history for non-edits', () => {
    const s = run([
      { type: 'setDuration', value: 'half' },
      { type: 'toggleDot' },
      { type: 'toggleInputMode' },
      { type: 'setKey', fifths: -3 },
      { type: 'setTimeSig', timeSig: { beats: 3, beatType: 4 } },
      { type: 'setClef', clef: 'bass' },
      { type: 'moveLeft' },
    ])
    expect(canUndo(s)).toBe(false)
    expect(s.keyFifths).toBe(-3)
    // Setting a pitch to the same value is a no-op.
    const t = run(add(60))
    expect(queryReducer(t, { type: 'setPitch', index: 0, midi: 60 }).past).toBe(t.past)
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

  it('toggles dots on a selected note or rest in normal mode with undo', () => {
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

  it('toggles dots on the target note in note-input mode and sticks for following notes', () => {
    let s = run([{ type: 'letter', letter: 0 }]) // enters inputMode, inserts C4 (quarter)
    expect(s.inputMode).toBe(true)
    expect(highlightTarget(s)).toBe(0)

    // Dot toggles the just-entered note and sticks for the next note.
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.notes[0].dotted).toBe(true)
    expect(s.dotted).toBe(true)
    s = queryReducer(s, { type: 'letter', letter: 1 }) // D4 inherits dot
    expect(s.notes[1].dotted).toBe(true)
    expect(highlightTarget(s)).toBe(1)

    // Moving left targets C4, mirrors its dot state, and toggling turns it off for both.
    s = queryReducer(s, { type: 'moveLeft' })
    expect(s.cursor).toBe(1)
    expect(highlightTarget(s)).toBe(0)
    expect(s.dotted).toBe(true)
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.notes[0].dotted).toBe(false)
    expect(s.dotted).toBe(false)

    // Undo restores C4's dot and toolbar state.
    s = queryReducer(s, { type: 'undo' })
    expect(s.notes[0].dotted).toBe(true)
    expect(s.dotted).toBe(true)

    // Rest targeted before caret in input mode can also be toggled (inherits dot, then toggleDot removes it).
    s = run([{ type: 'moveRight' }, { type: 'addRest' }], s)
    expect(s.notes[2]).toMatchObject({ midi: null, dotted: true })
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.notes[2]).toMatchObject({ midi: null, dotted: false })
  })

  it('only toggles input dot state when nothing is selected or targeted', () => {
    // Empty staff in note-input mode.
    let s = run([{ type: 'setInputMode', on: true }, { type: 'toggleDot' }])
    expect(highlightTarget(s)).toBeNull()
    expect(s.dotted).toBe(true)
    expect(canUndo(s)).toBe(false)

    // Caret at 0 in note-input mode (before any note).
    s = run([{ type: 'letter', letter: 0 }, { type: 'moveLeft' }])
    const pastBefore = s.past.length
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.cursor).toBe(0)
    expect(highlightTarget(s)).toBeNull()
    expect(s.notes[0].dotted).toBe(false)
    expect(s.dotted).toBe(true)
    expect(s.past.length).toBe(pastBefore)

    // Normal mode with no selection does not alter the note before the caret.
    s = run(add(60))
    const normalPast = s.past.length
    s = queryReducer(s, { type: 'toggleDot' })
    expect(s.inputMode).toBe(false)
    expect(s.selected).toBeNull()
    expect(s.notes[0].dotted).toBe(false)
    expect(s.dotted).toBe(true)
    expect(s.past.length).toBe(normalPast)
  })

  it('changes duration on a selected note in normal mode, and only next note in note-input mode', () => {
    let s = run([...add(60, 62), { type: 'select', index: 0 }, { type: 'setDuration', value: 'half' }])
    expect(s.notes[0].value).toBe('half')
    expect(s.value).toBe('half')
    s = queryReducer(s, { type: 'undo' })
    expect(s.notes[0].value).toBe('quarter')
    expect(s.value).toBe('quarter')

    // In note-input mode after entering a note (selected === null), setDuration only changes the next note.
    s = run([{ type: 'letter', letter: 0 }, { type: 'setDuration', value: 'eighth' }])
    expect(s.notes[0].value).toBe('quarter')
    expect(s.value).toBe('eighth')
    s = queryReducer(s, { type: 'letter', letter: 1 })
    expect(s.notes[1].value).toBe('eighth')
  })

  it('highlightTarget matches editTarget in note-input mode and mirrors toolbar on caret moves', () => {
    let s = run([
      { type: 'setDuration', value: 'half' },
      { type: 'letter', letter: 0 },
      { type: 'setDuration', value: 'eighth' },
      { type: 'toggleDot' },
      { type: 'letter', letter: 1 },
    ])
    // In input mode, highlightTarget always equals editTarget.
    expect(highlightTarget(s)).toBe(editTarget(s))
    expect(highlightTarget(s)).toBe(1)
    expect(s.value).toBe('eighth')
    expect(s.dotted).toBe(true)

    // Dot toggles the highlighted target (C4) and carries forward to the next note (D4).
    expect(s.notes[0]).toMatchObject({ value: 'half', dotted: true })
    expect(s.notes[1]).toMatchObject({ value: 'eighth', dotted: true })

    s = queryReducer(s, { type: 'moveLeft' })
    expect(highlightTarget(s)).toBe(editTarget(s))
    expect(highlightTarget(s)).toBe(0)
    expect(s.value).toBe('half')
    expect(s.dotted).toBe(true)

    s = queryReducer(s, { type: 'moveLeft' })
    expect(highlightTarget(s)).toBe(editTarget(s))
    expect(highlightTarget(s)).toBeNull()

    s = queryReducer(s, { type: 'setCursor', index: 2 })
    expect(highlightTarget(s)).toBe(editTarget(s))
    expect(highlightTarget(s)).toBe(1)
    expect(s.value).toBe('eighth')

    // Leaving input mode stops highlighting the note before the caret when nothing is selected.
    s = queryReducer(s, { type: 'escape' })
    expect(s.inputMode).toBe(false)
    expect(s.selected).toBeNull()
    expect(highlightTarget(s)).toBeNull()

    // Re-entering input mode highlights editTarget again and syncs toolbar.
    s = queryReducer(s, { type: 'setDuration', value: 'whole' })
    s = queryReducer(s, { type: 'toggleInputMode' })
    expect(highlightTarget(s)).toBe(editTarget(s))
    expect(highlightTarget(s)).toBe(1)
    expect(s.value).toBe('eighth')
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
})
