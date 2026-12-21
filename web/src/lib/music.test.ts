import { describe, expect, it } from 'vitest'
import { durationQuarters, keySigName, measureQuarters, midiToName, quartersToSeconds, totalQuarters } from './music'
import { decompose, notesToMusicXml } from './musicxml'
import { instrumentLabel, lineLabel, measureRange, transpositionLabel } from './format'
import { sequenceToEvents } from '../hooks/usePlayback'

describe('durations', () => {
  it('computes plain and dotted lengths in quarters', () => {
    expect(durationQuarters('whole', false)).toBe(4)
    expect(durationQuarters('half', false)).toBe(2)
    expect(durationQuarters('quarter', false)).toBe(1)
    expect(durationQuarters('eighth', false)).toBe(0.5)
    expect(durationQuarters('sixteenth', false)).toBe(0.25)
    expect(durationQuarters('half', true)).toBe(3)
    expect(durationQuarters('quarter', true)).toBe(1.5)
    expect(durationQuarters('eighth', true)).toBe(0.75)
    expect(durationQuarters('sixteenth', true)).toBe(0.375)
  })

  it('converts quarters to seconds at a tempo', () => {
    expect(quartersToSeconds(1, 100)).toBeCloseTo(0.6)
    expect(quartersToSeconds(4, 120)).toBeCloseTo(2)
    expect(totalQuarters([{ duration: 1 }, { duration: 0.75 }, { duration: 0.25 }])).toBe(2)
  })

  it('measure lengths', () => {
    expect(measureQuarters({ beats: 4, beatType: 4 })).toBe(4)
    expect(measureQuarters({ beats: 3, beatType: 4 })).toBe(3)
    expect(measureQuarters({ beats: 6, beatType: 8 })).toBe(3)
    expect(measureQuarters(null)).toBe(4)
  })

  it('decomposes lengths into writable note values', () => {
    expect(decompose(4).map((v) => v[0])).toEqual([4])
    expect(decompose(2.5).map((v) => v[0])).toEqual([2, 0.5])
    expect(decompose(1.75).map((v) => v[0])).toEqual([1.5, 0.25])
  })

  it('places rests in the timeline for playback', () => {
    const ev = sequenceToEvents([
      { midi: 60, duration: 1 },
      { midi: null, duration: 0.5 },
      { midi: 62, duration: 0.5 },
    ])
    expect(ev).toEqual([
      { midi: 60, time: 0, duration: 1, index: 0 },
      { midi: 62, time: 1.5, duration: 0.5, index: 2 },
    ])
  })
})

describe('names and labels', () => {
  it('names pitches and keys', () => {
    expect(midiToName(60)).toBe('C4')
    expect(midiToName(61, true)).toBe('C#4')
    expect(midiToName(48)).toBe('C3')
    expect(keySigName({ fifths: -3, mode: 'minor' })).toBe('C minor')
    expect(keySigName({ fifths: 2, mode: 'major' })).toBe('D major')
  })

  it('formats result labels', () => {
    const base = { lineId: 1, part: 'P1', voice: null, track: null, isTop: true, noteCount: 10 }
    expect(lineLabel({ ...base, kind: 'skyline', staff: 1 })).toBe('Right hand (staff 1) · top line')
    expect(lineLabel({ ...base, kind: 'bass', staff: null })).toBe('Bass')
    expect(lineLabel({ ...base, kind: 'voice', staff: null, voice: '2' })).toBe('Voice 2')
    expect(lineLabel({ ...base, part: 'Violin I', kind: 'skyline', staff: 1 })).toBe('Violin I · top line')
    expect(lineLabel({ ...base, part: 'Piano', kind: 'skyline', staff: 2 })).toBe('Left hand (staff 2) · top line')
    expect(lineLabel({ ...base, part: null, kind: 'skyline', staff: null })).toBe('Top line · all instruments')
    expect(instrumentLabel(['piano', 'solo piano'])).toBe('Solo piano')
    expect(instrumentLabel(['strings', 'woodwinds'])).toBe('Strings, woodwinds')
    expect(instrumentLabel(['other'])).toBe('')
    expect(measureRange({ startMeasure: 5, endMeasure: 8, startBeat: 0, endBeat: 1, startMeasureLabel: '5', endMeasureLabel: '8' })).toBe('m. 5–8')
    expect(transpositionLabel(3)).toBe('+3 semitones')
    expect(transpositionLabel(-1)).toBe('−1 semitone')
    expect(transpositionLabel(-12)).toBe('Same pitches · 1 octave lower')
    expect(transpositionLabel(24)).toBe('Same pitches · 2 octaves higher')
  })
})

describe('musicxml', () => {
  it('splits notes across bar lines with ties and pads the last bar', () => {
    const xml = notesToMusicXml([
      { midi: 60, duration: 3 },
      { midi: 62, duration: 2 },
    ])
    expect(xml.match(/<measure /g)).toHaveLength(2)
    expect(xml).toContain('<tie type="start"/>')
    expect(xml).toContain('<tie type="stop"/>')
    expect(xml.match(/<rest\/>/g)?.length).toBeGreaterThan(0)
  })
})
