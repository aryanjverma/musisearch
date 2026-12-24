/**
 * Turns a recording of one voice (humming, singing, whistling) into notes. Runs entirely in the browser.
 *
 *  1. `trackPitch`: YIN pitch candidates per 10 ms frame, joined into one contour with Viterbi (fewer octave jumps).
 *  2. `segmentNotes`: a second Viterbi pass snaps the contour to semitones relative to the hummer's own tuning,
 *     then loudness dips split repeated notes ("da da").
 *  3. `quantize`: finds the beat that best explains the note lengths and rounds them to note values.
 */
import type { DurationName } from './music'

export interface PitchFrame {
  /** Fractional MIDI pitch, null when unvoiced. */
  pitch: number | null
  /** Loudness in dB (relative to full scale). */
  db: number
}

/** A hummed note, in seconds from the start of the recording. */
export interface HummedNote {
  midi: number
  start: number
  end: number
}

export interface TranscribedNote {
  midi: number | null
  value: DurationName
  dotted: boolean
}

export const FRAME_SECONDS = 0.01

const ANALYSIS_RATE = 11025
const WINDOW = 512
/** Frames are analysed from their first sample; notes are timed by the middle of the window. */
const FRAME_CENTER_SECONDS = WINDOW / 2 / ANALYSIS_RATE
const MIN_HZ = 60
const MAX_HZ = 1100
const CANDIDATES = 4
/** YIN's normalized difference: 0 = perfectly periodic, 1 = noise. */
const MAX_APERIODICITY = 0.35
const UNVOICED_COST = 0.3
const VOICING_CHANGE_COST = 0.25
const JUMP_COST = 0.06
/** Frames this far below the loud parts of the recording are silence. */
const SILENCE_BELOW_PEAK_DB = 32
const SILENCE_FLOOR_DB = -62

const NOTE_CHANGE_COST = 14
const MIN_NOTE_SECONDS = 0.08
/** A loudness dip this deep inside a held pitch is a repeated note. */
const DIP_DB = 5
/** Silences shorter than this belong to the note before them. */
const MIN_REST_SECONDS = 0.45

const hzToMidi = (hz: number) => 69 + 12 * Math.log2(hz / 440)

/** Low-pass and resample to ANALYSIS_RATE: each output sample averages the input around it (triangular window). */
function resample(samples: Float32Array, sampleRate: number): Float32Array {
  const ratio = sampleRate / ANALYSIS_RATE
  if (ratio <= 1.01) return samples
  const out = new Float32Array(Math.floor(samples.length / ratio))
  for (let i = 0; i < out.length; i++) {
    const center = i * ratio
    const lo = Math.max(0, Math.ceil(center - ratio))
    const hi = Math.min(samples.length - 1, Math.floor(center + ratio))
    let sum = 0
    let weights = 0
    for (let j = lo; j <= hi; j++) {
      const w = 1 - Math.abs(j - center) / ratio
      sum += samples[j] * w
      weights += w
    }
    out[i] = weights > 0 ? sum / weights : 0
  }
  return out
}

interface Candidate {
  pitch: number
  cost: number
}

export function trackPitch(samples: Float32Array, sampleRate: number): PitchFrame[] {
  const x = resample(samples, sampleRate)
  const rate = Math.min(sampleRate, ANALYSIS_RATE)
  const minLag = Math.floor(rate / MAX_HZ)
  const maxLag = Math.ceil(rate / MIN_HZ)
  const hop = rate * FRAME_SECONDS
  const count = Math.max(0, Math.floor((x.length - WINDOW - maxLag) / hop))
  const db = new Float32Array(count)
  for (let f = 0; f < count; f++) {
    const at = Math.round(f * hop)
    let energy = 0
    for (let i = 0; i < WINDOW; i++) energy += x[at + i] * x[at + i]
    db[f] = 10 * Math.log10(energy / WINDOW + 1e-10)
  }
  const loud = Float32Array.from(db).sort()[Math.floor(count * 0.95)] ?? 0
  const floor = Math.max(SILENCE_FLOOR_DB, loud - SILENCE_BELOW_PEAK_DB)

  const diff = new Float32Array(maxLag + 2)
  const candidates: Candidate[][] = []
  for (let f = 0; f < count; f++) {
    if (db[f] < floor) {
      candidates.push([])
      continue
    }
    const at = Math.round(f * hop)
    let running = 0
    diff[0] = 1
    for (let lag = 1; lag <= maxLag + 1; lag++) {
      let sum = 0
      for (let i = 0; i < WINDOW; i++) {
        const d = x[at + i] - x[at + i + lag]
        sum += d * d
      }
      running += sum
      diff[lag] = running > 0 ? (sum * lag) / running : 1
    }
    const found: Candidate[] = []
    for (let lag = Math.max(2, minLag); lag <= maxLag; lag++) {
      const [a, b, c] = [diff[lag - 1], diff[lag], diff[lag + 1]]
      if (b > MAX_APERIODICITY || b > a || b >= c) continue
      const curve = a - 2 * b + c
      const shift = curve > 0 ? (a - c) / (2 * curve) : 0
      // Multiples of the true period also match; the small lag term prefers the shortest.
      found.push({ pitch: hzToMidi(rate / (lag + shift)), cost: b + 0.05 * Math.log2(lag / minLag) })
    }
    candidates.push(found.sort((p, q) => p.cost - q.cost).slice(0, CANDIDATES))
  }

  // Viterbi over candidates; the last state of every frame is "unvoiced".
  let costs = [0]
  let previous: Candidate[] = []
  const back: number[][] = []
  for (const current of candidates) {
    const next: number[] = []
    const from: number[] = []
    for (let s = 0; s <= current.length; s++) {
      const voiced = s < current.length
      let best = Infinity
      let arg = 0
      for (let p = 0; p <= previous.length; p++) {
        const wasVoiced = p < previous.length
        const move =
          voiced !== wasVoiced
            ? VOICING_CHANGE_COST
            : voiced
              ? JUMP_COST * Math.min(12, Math.abs(current[s].pitch - previous[p].pitch))
              : 0
        if (costs[p] + move < best) {
          best = costs[p] + move
          arg = p
        }
      }
      next.push(best + (voiced ? current[s].cost : current.length > 0 ? UNVOICED_COST : 0))
      from.push(arg)
    }
    back.push(from)
    costs = next
    previous = current
  }
  const frames: PitchFrame[] = new Array(count)
  let state = costs.indexOf(Math.min(...costs))
  for (let f = count - 1; f >= 0; f--) {
    frames[f] = { pitch: candidates[f][state]?.pitch ?? null, db: db[f] }
    state = back[f][state]
  }
  return frames
}

/** How far the hummer is from A440 tuning, in semitones (-0.5..0.5): the circular mean of the pitch fractions. */
function tuningOffset(frames: PitchFrame[]): number {
  let re = 0
  let im = 0
  for (let i = 2; i < frames.length; i++) {
    const [p, q] = [frames[i].pitch, frames[i - 2].pitch]
    if (p === null || q === null || Math.abs(p - q) > 0.15) continue // glides say nothing about tuning
    re += Math.cos(2 * Math.PI * p)
    im += Math.sin(2 * Math.PI * p)
  }
  return Math.atan2(im, re) / (2 * Math.PI)
}

/** Snap a run of voiced frames to semitones: staying near the pitch is free, changing note costs a fixed amount. */
function snapRun(pitches: number[]): number[] {
  const lo = Math.floor(Math.min(...pitches)) - 1
  const states = Math.ceil(Math.max(...pitches)) + 1 - lo + 1
  let costs = new Float64Array(states)
  const back: Int16Array[] = []
  for (const p of pitches) {
    const best = costs.indexOf(Math.min(...costs))
    const from = new Int16Array(states)
    const next = new Float64Array(states)
    for (let s = 0; s < states; s++) {
      const change = costs[best] + NOTE_CHANGE_COST
      from[s] = change < costs[s] ? best : s
      next[s] = Math.min(change, costs[s]) + Math.min(2, Math.abs(p - (s + lo)))
    }
    back.push(from)
    costs = next
  }
  const out = new Array<number>(pitches.length)
  let s = costs.indexOf(Math.min(...costs))
  for (let i = pitches.length - 1; i >= 0; i--) {
    out[i] = s + lo
    s = back[i][s]
  }
  return out
}

/** Frames inside [from, to) where the loudness dips and recovers. */
function loudnessDips(db: number[], from: number, to: number): number[] {
  const dips: number[] = []
  let peak = -Infinity
  let low = Infinity
  let at = from
  for (let i = from; i < to; i++) {
    if (db[i] < low) {
      low = db[i]
      at = i
    }
    if (db[i] > low + DIP_DB && peak > low + DIP_DB) {
      dips.push(at)
      peak = db[i]
      low = db[i]
    } else if (db[i] > peak) {
      peak = db[i]
      low = db[i]
    }
  }
  return dips
}

export function segmentNotes(frames: PitchFrame[]): HummedNote[] {
  const tuning = tuningOffset(frames)
  const db = frames.map((_, i) => {
    const near = frames.slice(Math.max(0, i - 1), i + 2)
    return near.reduce((s, f) => s + f.db, 0) / near.length
  })
  const minFrames = Math.round(MIN_NOTE_SECONDS / FRAME_SECONDS)
  const notes: { midi: number; from: number; to: number }[] = []
  for (let i = 0; i < frames.length; ) {
    if (frames[i].pitch === null) {
      i++
      continue
    }
    let end = i
    while (end < frames.length && frames[end].pitch !== null) end++
    const snapped = snapRun(frames.slice(i, end).map((f) => f.pitch! - tuning))
    for (let a = i; a < end; ) {
      let b = a
      while (b < end && snapped[b - i] === snapped[a - i]) b++
      const cuts = [a, ...loudnessDips(db, a, b).filter((c) => c - a >= minFrames && b - c >= minFrames), b]
      for (let k = 1; k < cuts.length; k++)
        if (cuts[k] - cuts[k - 1] >= minFrames) notes.push({ midi: snapped[a - i], from: cuts[k - 1], to: cuts[k] })
      a = b
    }
    i = end
  }
  const pitches = notes.map((n) => {
    // The middle of the note: its ends slide from and to the neighbours.
    const trim = Math.floor((n.to - n.from) / 4)
    const middle = frames.slice(n.from + trim, n.to - trim).map((f) => f.pitch!)
    return middle.sort((p, q) => p - q)[middle.length >> 1]
  })
  const rounded = roundPitches(pitches, tuning)
  const seconds = (frame: number) => frame * FRAME_SECONDS + FRAME_CENTER_SECONDS
  const out: HummedNote[] = []
  notes.forEach((n, i) => {
    const before = notes[i - 1]
    // Two halves of one wobbly note: adjacent, not split by a dip, and rounded to the same pitch.
    if (before && before.to === n.from && before.midi !== n.midi && rounded[i] === rounded[i - 1])
      out[out.length - 1].end = seconds(n.to)
    else out.push({ midi: rounded[i], start: seconds(n.from), end: seconds(n.to) })
  })
  return out
}

const MAJOR_SCALE = [0, 2, 4, 5, 7, 9, 11]
const OFF_KEY_COST = 0.15
const DRIFT_COST = 0.2
const TUNING_STEP = 0.1
/** Tunings considered, in steps either side of the overall one. */
const TUNING_RANGE = 7

/**
 * Round note pitches to semitones. People hum between the keys and drift, so rounding each note by itself gives
 * many off-by-one intervals. Instead, for each of the 12 keys, find the slowly drifting tuning that puts the notes
 * closest to semitones, with a small cost for notes outside the key, and keep the best.
 */
function roundPitches(pitches: number[], tuning: number): number[] {
  let best: number[] = []
  let bestCost = Infinity
  const states = 2 * TUNING_RANGE + 1
  const offsets = Array.from({ length: states }, (_, s) => tuning + (s - TUNING_RANGE) * TUNING_STEP)
  for (let key = 0; key < 12; key++) {
    const inKey = Array.from({ length: 12 }, (_, pc) => MAJOR_SCALE.includes((pc - key + 12) % 12))
    let costs = new Array<number>(states).fill(0)
    const steps: { from: number; midi: number }[][] = []
    for (const pitch of pitches) {
      const step: { from: number; midi: number }[] = []
      const next: number[] = []
      for (let s = 0; s < states; s++) {
        let from = s
        for (let p = 0; p < states; p++)
          if (costs[p] + DRIFT_COST * Math.abs(p - s) * TUNING_STEP < costs[from] + DRIFT_COST * Math.abs(from - s) * TUNING_STEP) from = p
        const exact = pitch - offsets[s]
        let midi = 0
        let miss = Infinity
        for (const m of [Math.floor(exact), Math.floor(exact) + 1]) {
          const cost = (exact - m) ** 2 + (inKey[((m % 12) + 12) % 12] ? 0 : OFF_KEY_COST)
          if (cost < miss) {
            miss = cost
            midi = m
          }
        }
        next.push(costs[from] + DRIFT_COST * Math.abs(from - s) * TUNING_STEP + miss)
        step.push({ from, midi })
      }
      steps.push(step)
      costs = next
    }
    const cost = Math.min(...costs)
    if (cost >= bestCost) continue
    bestCost = cost
    let s = costs.indexOf(cost)
    best = new Array<number>(pitches.length)
    for (let i = pitches.length - 1; i >= 0; i--) {
      best[i] = steps[i][s].midi
      s = steps[i][s].from
    }
  }
  return best
}

const VALUES: { quarters: number; value: DurationName; dotted: boolean }[] = [
  { quarters: 0.25, value: 'sixteenth', dotted: false },
  { quarters: 0.5, value: 'eighth', dotted: false },
  { quarters: 0.75, value: 'eighth', dotted: true },
  { quarters: 1, value: 'quarter', dotted: false },
  { quarters: 1.5, value: 'quarter', dotted: true },
  { quarters: 2, value: 'half', dotted: false },
  { quarters: 3, value: 'half', dotted: true },
  { quarters: 4, value: 'whole', dotted: false },
]
/** Extra cost of uncommon values, so noise isn't explained with dotted notes and sixteenths. */
const VALUE_COST = [0.12, 0, 0.12, 0, 0.06, 0, 0.06, 0.06]

function nearestValue(quarters: number): { index: number; cost: number } {
  let best = { index: 0, cost: Infinity }
  VALUES.forEach((v, index) => {
    const cost = Math.abs(Math.log2(quarters / v.quarters)) + VALUE_COST[index]
    if (cost < best.cost) best = { index, cost }
  })
  return best
}

/** Round note lengths (onset to onset) to note values at the tempo that fits them best; long silences become rests. */
export function quantize(notes: HummedNote[]): TranscribedNote[] {
  const lengths: { midi: number | null; seconds: number }[] = []
  notes.forEach((n, i) => {
    const next = notes[i + 1]
    const rest = next && next.start - n.end >= MIN_REST_SECONDS
    lengths.push({ midi: n.midi, seconds: (next && !rest ? next.start : n.end) - n.start })
    if (rest) lengths.push({ midi: null, seconds: next.start - n.end })
  })
  let beat = 0.6
  let best = Infinity
  for (let bpm = 60; bpm <= 160; bpm += 1) {
    const seconds = 60 / bpm
    // Without a preference for moderate tempos, doubling the tempo would fit equally well.
    let cost = 0.1 * Math.abs(Math.log2(bpm / 100)) * lengths.length
    for (const l of lengths) cost += nearestValue(l.seconds / seconds).cost
    if (cost < best) {
      best = cost
      beat = seconds
    }
  }
  return lengths.map((l) => {
    const { value, dotted } = VALUES[nearestValue(l.seconds / beat).index]
    return { midi: l.midi, value, dotted }
  })
}

export function transcribe(samples: Float32Array, sampleRate: number): TranscribedNote[] {
  return quantize(segmentNotes(trackPitch(samples, sampleRate)))
}
