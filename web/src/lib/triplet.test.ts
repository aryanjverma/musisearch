import { describe, expect, it } from 'vitest'
import { canStartTriplet, initialQueryState, noteQuarters, queryReducer, toQueryNotes, type QueryAction, type QueryState } from '../state/queryReducer'
import { layoutMeasures, UNITS_PER_QUARTER } from './notation'
import { notesToMusicXml } from './musicxml'
import { mapKey } from './keymap'
import { sequenceToEvents } from '../hooks/usePlayback'
import { mockSearch } from '../api/mock'

const reduce = (s: QueryState, ...actions: QueryAction[]) => actions.reduce(queryReducer, s)
const start = () => reduce(initialQueryState, { type: 'setDuration', value: 'eighth' }, { type: 'startTriplet' })

describe('triplet entry', () => {
  it('fills three reserved slots from letters, piano and rests, then resumes normal entry', () => {
    const s = reduce(start(), { type: 'letter', letter: 0 }, { type: 'addNote', midi: 64 }, { type: 'addRest' }, { type: 'insertNote', midi: 67 })
    expect(s.tripletEntry).toBeNull()
    expect(toQueryNotes(s.notes)).toEqual([
      { midi: 60, duration: 1 / 3 }, { midi: 64, duration: 1 / 3 },
      { midi: null, duration: 1 / 3 }, { midi: 67, duration: 0.5 },
    ])
    expect(sequenceToEvents(toQueryNotes(s.notes)).map((e) => e.time)).toEqual([0, 1 / 3, 1])
  })

  it('supports exactly the four allowed values and ignores dots and value changes during entry', () => {
    for (const value of ['half', 'quarter', 'eighth', 'sixteenth'] as const) {
      const s = reduce(initialQueryState, { type: 'setDuration', value }, { type: 'toggleDot' }, { type: 'startTriplet' })
      expect(s.notes).toHaveLength(3)
      expect(s.notes.every((n) => !n.dotted)).toBe(true)
      expect(queryReducer(s, { type: 'toggleDot' })).toBe(s)
      expect(queryReducer(s, { type: 'setDuration', value: 'whole' })).toBe(s)
    }
    for (const value of ['whole', 'thirtySecond', 'sixtyFourth'] as const) {
      expect(canStartTriplet({ ...initialQueryState, value })).toBe(false)
    }
  })

  it('rejects a group that crosses a bar and insertion inside a group', () => {
    const s = reduce(initialQueryState, { type: 'load', notes: [{ midi: 60, value: 'half', dotted: true }] })
    expect(canStartTriplet(s)).toBe(false)
    expect(canStartTriplet({ ...s, value: 'eighth' })).toBe(true)
    const filled = reduce(start(), { type: 'addRest' }, { type: 'addRest' }, { type: 'addRest' }, { type: 'setCursor', index: 1 })
    expect(queryReducer(filled, { type: 'insertNote', midi: 65 })).toEqual(filled)
    expect(canStartTriplet(filled)).toBe(false)
  })

  it('preserves pitch editing, rest deletion and exact undo/redo including entry state', () => {
    const s = reduce(start(), { type: 'insertNote', midi: 60 }, { type: 'insertNote', midi: 62 }, { type: 'insertNote', midi: 64 })
    const pitched = queryReducer(s, { type: 'setPitch', index: 1, midi: 67 })
    expect(pitched.notes[1].triplet).toBe(s.notes[1].triplet)
    expect(noteQuarters(pitched.notes[1])).toBe(1 / 3)
    const removed = queryReducer(pitched, { type: 'deleteAt', index: 1 })
    expect(removed.notes).toHaveLength(3)
    expect(removed.notes[1].midi).toBeNull()
    expect(queryReducer(removed, { type: 'undo' }).notes).toEqual(pitched.notes)
    expect(reduce(removed, { type: 'undo' }, { type: 'redo' }).notes).toEqual(removed.notes)
    expect(queryReducer(s, { type: 'toggleDot' })).toBe(s)
    expect(queryReducer(s, { type: 'undo' }).tripletEntry?.slot).toBe(2)
  })

  it('lays out integer triplet ticks without ties and emits valid MusicXML', () => {
    const s = start()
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

  it('maps Ctrl+3 without changing plain 3', () => {
    expect(mapKey({ code: 'Digit3', key: '3', ctrlKey: true })).toEqual({ type: 'triplet' })
    expect(mapKey({ code: 'Digit3', key: '3' })).toEqual({ type: 'duration', name: 'sixteenth' })
  })

  it('keeps ratio-based mock search working with exact triplet durations', async () => {
    const result = await mockSearch({ mode: 'exact', notes: [60, 60, 67, 67, 69, 69].map((midi) => ({ midi, duration: 1 / 3 })) })
    const hit = result.results.find((r) => r.song.id === 'twinkle')
    expect(hit?.scoreBreakdown.rhythm).toBe(1)
  })
})
