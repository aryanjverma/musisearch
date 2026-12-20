import { describe, expect, it } from 'vitest'
import { canMakeTriplet, initialQueryState, noteQuarters, queryReducer, toQueryNotes, type QueryAction, type QueryState } from '../state/queryReducer'
import { layoutMeasures, UNITS_PER_QUARTER } from './notation'
import { notesToMusicXml } from './musicxml'
import { mapKey } from './keymap'
import { sequenceToEvents } from '../hooks/usePlayback'
import { mockSearch } from '../api/mock'

const reduce = (s: QueryState, ...actions: QueryAction[]) => actions.reduce(queryReducer, s)
const midis = (s: QueryState) => s.notes.map((n) => n.midi)
/** C (quarter) turned into a triplet: [C, rest, rest] as triplet eighths, waiting for slot 2. */
const start = () => reduce(initialQueryState, { type: 'letter', letter: 0 }, { type: 'makeTriplet' })

describe('triplet entry', () => {
  it('T turns the selected note into a triplet as long as it; next notes fill the group, then continue after it', () => {
    let s = start()
    expect(s.notes.map((n) => n.value)).toEqual(['eighth', 'eighth', 'eighth'])
    expect(midis(s)).toEqual([60, null, null])
    expect(s.selected).toBe(0)
    s = reduce(s, { type: 'addNote', midi: 64 }, { type: 'addRest' }, { type: 'insertNote', midi: 67 })
    expect(s.tripletEntry).toBeNull()
    expect(toQueryNotes(s.notes)).toEqual([
      { midi: 60, duration: 1 / 3 }, { midi: 64, duration: 1 / 3 },
      { midi: null, duration: 1 / 3 }, { midi: 67, duration: 0.5 },
    ])
    expect(sequenceToEvents(toQueryNotes(s.notes)).map((e) => e.time)).toEqual([0, 1 / 3, 1])
  })

  it('maps each value to the triplet one size smaller and keeps the total length', () => {
    const cases = [['whole', 'half'], ['half', 'quarter'], ['quarter', 'eighth'], ['eighth', 'sixteenth']] as const
    for (const [from, to] of cases) {
      const s = reduce(initialQueryState, { type: 'addNote', midi: 60 }, { type: 'setDuration', value: from }, { type: 'makeTriplet' })
      expect(s.notes.map((n) => n.value)).toEqual([to, to, to])
      const total = s.notes.reduce((t, n) => t + noteQuarters(n), 0)
      expect(total).toBeCloseTo(noteQuarters({ id: 0, midi: 60, value: from, dotted: false }))
    }
    for (const value of ['sixteenth', 'thirtySecond', 'sixtyFourth'] as const) {
      const s = reduce(initialQueryState, { type: 'addNote', midi: 60 }, { type: 'setDuration', value })
      expect(canMakeTriplet(s)).toBe(false)
    }
    // dotted notes and notes already in a triplet can't be converted
    expect(canMakeTriplet(reduce(initialQueryState, { type: 'addNote', midi: 60 }, { type: 'toggleDot' }))).toBe(false)
    expect(canMakeTriplet(start())).toBe(false)
  })

  it('T on an empty staff makes three triplet rests that letters fill from the first', () => {
    const s = reduce(initialQueryState, { type: 'makeTriplet' }, { type: 'letter', letter: 0 }, { type: 'letter', letter: 1 }, { type: 'letter', letter: 2 })
    expect(midis(s)).toEqual([60, 62, 64])
    expect(s.notes.every((n) => n.value === 'eighth' && n.triplet !== undefined)).toBe(true)
  })

  it('ignores dots and value changes on triplet notes', () => {
    const s = start()
    expect(queryReducer(s, { type: 'toggleDot' })).toBe(s)
    expect(queryReducer(s, { type: 'setDuration', value: 'whole' }).notes).toEqual(s.notes)
  })

  it('rejects a triplet that would cross a bar line', () => {
    // quarter on beat 4.5 of 4/4 is tied over the bar
    const s = reduce(initialQueryState, { type: 'load', notes: [{ midi: 60, value: 'half', dotted: true }, { midi: 62, value: 'eighth' }, { midi: 64, value: 'quarter' }] })
    expect(canMakeTriplet(s)).toBe(false)
    expect(queryReducer(s, { type: 'makeTriplet' })).toBe(s)
    expect(canMakeTriplet(reduce(s, { type: 'select', index: 0 }))).toBe(false) // dotted
  })

  it('typing on an earlier triplet note overwrites the next one, like MuseScore', () => {
    let s = reduce(start(), { type: 'letter', letter: 1 }, { type: 'letter', letter: 2 })
    expect(midis(s)).toEqual([60, 62, 64])
    s = reduce(s, { type: 'select', index: 0 }, { type: 'letter', letter: 3 })
    expect(midis(s)).toEqual([60, 65, 64])
    expect(s.selected).toBe(1)
  })

  it('deleting a triplet note makes it a rest; deleting a rest removes the whole triplet', () => {
    let s = reduce(start(), { type: 'letter', letter: 1 }, { type: 'letter', letter: 2 }, { type: 'letter', letter: 4 })
    expect(midis(s)).toEqual([60, 62, 64, 67])
    s = reduce(s, { type: 'select', index: 1 }, { type: 'backspace' })
    expect(midis(s)).toEqual([60, null, 64, 67])
    expect(s.notes[1].triplet).toBeDefined()
    s = queryReducer(s, { type: 'backspace' }) // the rest: triplet gone
    expect(midis(s)).toEqual([67])
    expect(s.notes.some((n) => n.triplet !== undefined)).toBe(false)
    expect(queryReducer(s, { type: 'undo' }).notes).toHaveLength(4)
  })

  it('a range that touches a triplet deletes the whole triplet', () => {
    let s = reduce(start(), { type: 'letter', letter: 1 }, { type: 'letter', letter: 2 }, { type: 'letter', letter: 4 })
    s = reduce(s, { type: 'select', index: 3 }, { type: 'moveLeft', extend: true })
    expect(s.anchor).toBe(3)
    s = queryReducer(s, { type: 'delete' })
    expect(midis(s)).toEqual([])
  })

  it('when closing the gap would push a later triplet over a bar line, the deleted notes become rests', () => {
    // 4/4: half, quarter, eighth, eighth | triplet (from a quarter) on beat 1 of bar 2
    let s = reduce(initialQueryState, { type: 'load', notes: [
      { midi: 60, value: 'half' }, { midi: 62, value: 'quarter' }, { midi: 64, value: 'eighth' }, { midi: 65, value: 'eighth' }, { midi: 67, value: 'quarter' },
    ] })
    s = queryReducer(s, { type: 'makeTriplet' })
    expect(s.notes).toHaveLength(7)
    // removing an eighth would start the triplet half a beat before the bar line: keep the time as a rest
    s = reduce(s, { type: 'select', index: 2 }, { type: 'delete' })
    expect(midis(s)).toEqual([60, 62, null, 65, 67, null, null])
    // a whole triplet in the same spot becomes one rest as long as the triplet
    s = reduce(s, { type: 'select', index: 4 }, { type: 'moveRight', extend: true }, { type: 'backspace' })
    expect(midis(s)).toEqual([60, 62, null, 65])
  })

  it('preserves pitch editing and exact undo/redo including entry state', () => {
    const s = reduce(start(), { type: 'insertNote', midi: 62 }, { type: 'insertNote', midi: 64 })
    const pitched = queryReducer(s, { type: 'setPitch', index: 1, midi: 67 })
    expect(pitched.notes[1].triplet).toBe(s.notes[1].triplet)
    expect(noteQuarters(pitched.notes[1])).toBe(1 / 3)
    expect(reduce(pitched, { type: 'undo' }, { type: 'redo' }).notes).toEqual(pitched.notes)
    expect(queryReducer(s, { type: 'undo' }).tripletEntry?.slot).toBe(2)
  })

  it('lays out integer triplet ticks without ties and emits valid MusicXML', () => {
    const s = reduce(initialQueryState, { type: 'makeTriplet' })
    const ms = layoutMeasures(s.notes.map((n) => ({ ...n, quarters: noteQuarters(n) })), s.timeSig, 0)
    expect(ms[0].filled).toBe(UNITS_PER_QUARTER)
    expect(ms[0].pieces.map((p) => p.value)).toEqual(['eighth', 'eighth', 'eighth'])
    expect(ms[0].pieces.every((p) => !p.tieStart && !p.tieStop)).toBe(true)
    const xml = notesToMusicXml(toQueryNotes(s.notes))
    expect(xml).toContain('<divisions>96</divisions>')
    expect(xml.match(/<duration>32<\/duration>/g)).toHaveLength(3)
    expect(xml.match(/<time-modification>/g)).toHaveLength(3)
    expect(xml).toContain('<tuplet type="start" bracket="yes"/>')
    expect(xml).toContain('<tuplet type="stop" bracket="yes"/>')
  })

  it('maps T (and MuseScore Ctrl+3) to triplet without changing plain 3', () => {
    expect(mapKey({ code: 'KeyT', key: 't' })).toEqual({ type: 'triplet' })
    expect(mapKey({ code: 'Digit3', key: '3', ctrlKey: true })).toEqual({ type: 'triplet' })
    expect(mapKey({ code: 'Digit3', key: '3' })).toEqual({ type: 'duration', name: 'sixteenth' })
  })

  it('keeps ratio-based mock search working with exact triplet durations', async () => {
    const result = await mockSearch({ mode: 'exact', notes: [60, 60, 67, 67, 69, 69].map((midi) => ({ midi, duration: 1 / 3 })) })
    const hit = result.results.find((r) => r.song.id === 'twinkle')
    expect(hit?.scoreBreakdown.rhythm).toBe(1)
  })
})
