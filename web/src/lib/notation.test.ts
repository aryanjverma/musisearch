import { describe, expect, it } from 'vitest'
import { autoClef, layoutMeasures, measureUnits, splitUnits, UNITS_PER_QUARTER } from './notation'
import { applyAccidental, diatonicToMidi, keyAlter, KEY_OPTIONS, letterToMidi, spell, spelledName } from './pitch'

const name = (midi: number, fifths = 0) => spelledName(spell(midi, fifths))
const n = (midi: number | null, quarters: number) => ({ midi, quarters })
const FOUR = { beats: 4, beatType: 4 }

describe('key-signature spelling', () => {
  it('spells naturals and chromatic notes by key direction', () => {
    expect(name(60)).toBe('C4')
    expect(name(61)).toBe('C♯4')
    expect(name(70)).toBe('A♯4')
    expect(name(70, -1)).toBe('B♭4') // F major
    expect(name(61, -3)).toBe('D♭4') // E♭ major
    expect(name(66, 1)).toBe('F♯4') // G major
    expect(name(65, 2)).toBe('F4') // natural preferred over E♯ in D major
  })

  it('uses the key’s own letters, including E♯ / C♭', () => {
    expect(name(65, 6)).toBe('E♯4') // F♯ major
    expect(name(59, -6)).toBe('C♭4') // G♭ major: B natural sounds as C♭
    expect(name(60, 7)).toBe('B♯3') // C♯ major
  })

  it('knows each key’s accidentals', () => {
    expect([0, 1, 2, 3, 4, 5, 6].map((l) => keyAlter(2, l))).toEqual([1, 0, 0, 1, 0, 0, 0]) // D major: F♯ C♯
    expect([0, 1, 2, 3, 4, 5, 6].map((l) => keyAlter(-2, l))).toEqual([0, 0, -1, 0, 0, 0, -1]) // B♭ major
    expect(diatonicToMidi(4 * 7 + 6, -1)).toBe(70) // B♭4
    expect(KEY_OPTIONS).toHaveLength(15)
  })

  it('applies explicit accidentals', () => {
    expect(applyAccidental(66, 2, 'natural')).toBe(65)
    expect(applyAccidental(60, 0, 'sharp')).toBe(61)
    expect(applyAccidental(71, 0, 'flat')).toBe(70)
  })
})

describe('letter entry (MuseScore nearest octave)', () => {
  it('starts at middle C without a reference', () => {
    expect(letterToMidi(0, 0, null)).toBe(60)
    expect(letterToMidi(6, 0, null)).toBe(71)
    expect(letterToMidi(6, -1, null)).toBe(70)
  })

  it('picks the octave closest on the staff', () => {
    expect(letterToMidi(1, 0, 60)).toBe(62) // C4 -> D4
    expect(letterToMidi(6, 0, 60)).toBe(59) // C4 -> B3
    expect(letterToMidi(3, 0, 60)).toBe(65) // C4 -> F4 (3 steps up vs 4 down)
    expect(letterToMidi(4, 0, 60)).toBe(55) // C4 -> G3 (3 steps down vs 4 up)
    expect(letterToMidi(0, 0, 71)).toBe(72) // B4 -> C5
    expect(letterToMidi(2, 0, 67)).toBe(64) // G4 -> E4
    expect(letterToMidi(5, 0, 64)).toBe(69) // E4 -> A4
  })

  it('uses the spelled reference (B♯3 counts as a B)', () => {
    expect(letterToMidi(0, 7, 60)).toBe(61) // C♯ major: ref B♯3, next C is C♯4
  })

  it('applies the key signature and clamps to the piano range', () => {
    expect(letterToMidi(3, 1, 64)).toBe(66) // F♯ in G major
    expect(letterToMidi(0, 0, 108)).toBe(108)
    expect(letterToMidi(5, 0, 21)).toBe(21)
  })
})

describe('measure layout', () => {
  it('computes bar lengths in units', () => {
    expect(measureUnits(FOUR)).toBe(4 * UNITS_PER_QUARTER)
    expect(measureUnits({ beats: 6, beatType: 8 })).toBe(3 * UNITS_PER_QUARTER)
  })

  it('splits lengths into writable values', () => {
    expect(splitUnits(UNITS_PER_QUARTER * 2.5).map((v) => [v[1], v[2]])).toEqual([
      ['half', false],
      ['eighth', false],
    ])
    expect(splitUnits(UNITS_PER_QUARTER * 3).map((v) => [v[1], v[2]])).toEqual([['half', true]])
    expect(splitUnits(UNITS_PER_QUARTER * 3 / 32).map((v) => [v[1], v[2]])).toEqual([['sixtyFourth', true]])
  })

  it('fills measures and leaves an open last measure', () => {
    const ms = layoutMeasures([n(60, 1), n(62, 1), n(64, 1), n(65, 1), n(67, 2)], FOUR, 0)
    expect(ms).toHaveLength(2)
    expect(ms[0].complete).toBe(true)
    expect(ms[0].pieces.map((p) => p.noteIndex)).toEqual([0, 1, 2, 3])
    expect(ms[1].complete).toBe(false)
    expect(ms[1].filled).toBe(2 * UNITS_PER_QUARTER)
  })

  it('splits and ties notes across bar lines', () => {
    const ms = layoutMeasures([n(60, 3), n(62, 2), n(null, 2)], FOUR, 0)
    expect(ms).toHaveLength(2)
    const [a, b] = ms
    expect(a.pieces.map((p) => [p.noteIndex, p.value, p.dotted, p.tieStart, p.tieStop])).toEqual([
      [0, 'half', true, false, false],
      [1, 'quarter', false, true, false],
    ])
    expect(b.pieces.map((p) => [p.noteIndex, p.value, p.tieStart, p.tieStop])).toEqual([
      [1, 'quarter', false, true],
      [2, 'half', false, false], // rests are never tied
    ])
  })

  it('splits a long note over several bars (3/4)', () => {
    const ms = layoutMeasures([n(60, 1), n(67, 4)], { beats: 3, beatType: 4 }, 0)
    expect(ms.map((m) => m.pieces.map((p) => p.value))).toEqual([['quarter', 'half'], ['half']])
    expect(ms[0].pieces[1].tieStart).toBe(true)
    expect(ms[1].pieces[0].tieStop).toBe(true)
  })

  it('prints accidentals per measure and key', () => {
    // C major: F#, F# (carried), F (natural sign) | F# again in the next bar
    const ms = layoutMeasures([n(66, 1), n(66, 1), n(65, 1), n(60, 1), n(66, 1)], FOUR, 0)
    expect(ms[0].pieces.map((p) => p.accidental)).toEqual(['#', null, 'n', null])
    expect(ms[1].pieces[0].accidental).toBe('#')
    // D major: F# needs nothing, F needs a natural; B♭ major: B♭ needs nothing
    expect(layoutMeasures([n(66, 1), n(65, 1)], FOUR, 2)[0].pieces.map((p) => p.accidental)).toEqual([null, 'n'])
    expect(layoutMeasures([n(70, 1), n(71, 1)], FOUR, -2)[0].pieces.map((p) => p.accidental)).toEqual([null, 'n'])
    // octave-specific
    expect(layoutMeasures([n(66, 1), n(78, 1)], FOUR, 0)[0].pieces.map((p) => p.accidental)).toEqual(['#', '#'])
  })

  it('does not repeat the accidental on a tied continuation', () => {
    const ms = layoutMeasures([n(60, 3), n(61, 2), n(61, 1)], FOUR, 0)
    expect(ms[0].pieces[1].accidental).toBe('#')
    expect(ms[1].pieces[0].accidental).toBeNull() // tied over the bar
    expect(ms[1].pieces[1].accidental).toBe('#') // new note in the new bar needs it again
  })

  it('chooses a clef from the register', () => {
    expect(autoClef([60, 64, 67])).toBe('treble')
    expect(autoClef([40, 45, null, 50])).toBe('bass')
    expect(autoClef([])).toBe('treble')
  })
})
