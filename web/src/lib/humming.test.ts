import { describe, expect, it } from 'vitest'
import { quantize, segmentNotes, trackPitch, transcribe } from './humming'
import { DURATIONS } from './music'

const RATE = 44100

interface Hum {
  midi: number | null
  seconds: number
}

/** A voice-like tone: harmonics, vibrato, soft attacks, and some background noise. */
function hum(notes: Hum[], detune = 0): Float32Array {
  const out: number[] = []
  let phase = 0
  let seed = 1
  for (const n of notes) {
    const count = Math.round(n.seconds * RATE)
    for (let i = 0; i < count; i++) {
      const t = i / RATE
      seed = (seed * 16807) % 2147483647
      let v = (seed / 2147483647 - 0.5) * 0.004
      if (n.midi !== null) {
        const midi = n.midi + detune + 0.2 * Math.sin(2 * Math.PI * 5.5 * t)
        phase += (2 * Math.PI * 440 * 2 ** ((midi - 69) / 12)) / RATE
        const envelope = Math.min(1, t / 0.04, (n.seconds - t) / 0.04)
        v += 0.2 * envelope * (Math.sin(phase) + 0.6 * Math.sin(2 * phase) + 0.3 * Math.sin(3 * phase))
      }
      out.push(v)
    }
  }
  return Float32Array.from(out)
}

const TWINKLE = [60, 60, 67, 67, 69, 69, 67]
const twinkle = (shift = 0): Hum[] => TWINKLE.map((m, i) => ({ midi: m + shift, seconds: i === 6 ? 1.2 : 0.6 }))
const intervals = (notes: { midi: number | null }[]) => notes.slice(1).map((n, i) => n.midi! - notes[i].midi!)

describe('transcribe', () => {
  it('finds pitches, repeated notes and rhythm', () => {
    const notes = transcribe(hum(twinkle()), RATE)
    expect(notes.map((n) => n.midi)).toEqual(TWINKLE)
    expect(notes.map((n) => DURATIONS[n.value] * (n.dotted ? 1.5 : 1))).toEqual([1, 1, 1, 1, 1, 1, 2])
  })

  it.each([
    ['a low voice', -20, 0],
    ['a high voice', 14, 0],
    ['between the keys', 0, 0.45],
  ])('keeps the intervals of %s', (_, shift, detune) => {
    expect(intervals(transcribe(hum(twinkle(shift), detune), RATE))).toEqual(intervals(TWINKLE.map((midi) => ({ midi }))))
  })

  it('follows a hummer who drifts flat', () => {
    const drifting = twinkle().map((n, i) => ({ ...n, midi: n.midi! - i * 0.1 }))
    expect(intervals(transcribe(hum(drifting), RATE))).toEqual([0, 7, 0, 2, 0, -2])
  })

  it('returns nothing for silence, noise or an empty recording', () => {
    expect(transcribe(hum([{ midi: null, seconds: 2 }]), RATE)).toEqual([])
    expect(transcribe(new Float32Array(RATE), RATE)).toEqual([])
    expect(transcribe(new Float32Array(0), RATE)).toEqual([])
  })

  it('times notes from the start of the recording', () => {
    const [note] = segmentNotes(trackPitch(hum([{ midi: null, seconds: 1 }, { midi: 60, seconds: 0.5 }]), RATE))
    expect(note.start).toBeCloseTo(1, 1)
    expect(note.end).toBeCloseTo(1.5, 1)
  })
})

describe('quantize', () => {
  const line = (...spans: [number, number][]) => spans.map(([start, end]) => ({ midi: 60, start, end }))

  it('ignores breaths between notes but keeps long silences as rests', () => {
    const notes = quantize(line([0, 0.5], [0.6, 1.1], [1.2, 1.8], [2.4, 3]))
    expect(notes.map((n) => n.midi)).toEqual([60, 60, 60, null, 60])
  })

  it('gives the same rhythm at any tempo', () => {
    const at = (s: number) => quantize(line([0, s], [s, 1.5 * s], [1.5 * s, 2 * s], [2 * s, 4 * s]))
    const ratios = (s: number) => at(s).map((n) => DURATIONS[n.value] / DURATIONS[at(s)[0].value])
    expect(ratios(0.4)).toEqual([1, 0.5, 0.5, 2])
    expect(ratios(0.9)).toEqual([1, 0.5, 0.5, 2])
  })
})
