/**
 * Display layout of the query on a staff: split notes into measures (tied across bar lines), choose written note values
 * and decide which accidentals to print. Pure — the StaffEditor turns this into VexFlow objects.
 */
import type { TimeSig } from '../api/types'
import { DURATIONS, type DurationName } from './music'
import { keyAlter, spell, type Spelled } from './pitch'

/** Divisible by 3 and 32, so triplets and dotted 64ths have integer units. */
export const UNITS_PER_QUARTER = 96

/** Writable note values, longest first: [units, value, dotted]. */
const WRITABLE: [number, DurationName, boolean][] = [
  [192, 'whole', true],
  [128, 'whole', false],
  [96, 'half', true],
  [64, 'half', false],
  [48, 'quarter', true],
  [32, 'quarter', false],
  [24, 'eighth', true],
  [16, 'eighth', false],
  [12, 'sixteenth', true],
  [8, 'sixteenth', false],
  [6, 'thirtySecond', true],
  [4, 'thirtySecond', false],
  [3, 'sixtyFourth', true],
  [2, 'sixtyFourth', false],
]
WRITABLE.forEach((v) => { v[0] *= 3 })

export type AccidentalSign = '#' | 'b' | 'n' | '##' | 'bb'

export interface Piece {
  triplet?: number
  /** index of the query note this piece belongs to */
  noteIndex: number
  midi: number | null
  value: DurationName
  dotted: boolean
  units: number
  /** offset in the measure, in units */
  start: number
  /** tied to the next piece (same note continues) */
  tieStart: boolean
  /** continues the previous piece */
  tieStop: boolean
  spelling: Spelled | null
  /** accidental to print, or null */
  accidental: AccidentalSign | null
}

export interface Measure {
  pieces: Piece[]
  /** filled units */
  filled: number
  complete: boolean
}

export function measureUnits(ts: TimeSig): number {
  return Math.round((ts.beats * 4 * UNITS_PER_QUARTER) / ts.beatType)
}

/** Split a length (units) into writable note values, greedily (longest first). */
export function splitUnits(units: number): [number, DurationName, boolean][] {
  const out: [number, DurationName, boolean][] = []
  let rest = units
  while (rest >= 2) {
    const v = WRITABLE.find(([u]) => u <= rest)
    if (!v) break
    out.push(v)
    rest -= v[0]
  }
  return out
}

const SIGN: Record<number, AccidentalSign> = { 1: '#', [-1]: 'b', 0: 'n', 2: '##', [-2]: 'bb' }

/**
 * Lay a monophonic sequence out in measures. Notes crossing a bar line are split and tied; accidentals follow the usual
 * rules (key signature, carried through the measure, not repeated on a tied continuation).
 */
export function layoutMeasures(
  notes: { midi: number | null; quarters: number; triplet?: number; value?: DurationName }[],
  ts: TimeSig,
  fifths: number,
): Measure[] {
  const bar = measureUnits(ts)
  const measures: Measure[] = []
  let cur: Measure = { pieces: [], filled: 0, complete: false }
  let accState = new Map<string, number>()

  const closeMeasure = () => {
    cur.complete = cur.filled >= bar
    measures.push(cur)
    cur = { pieces: [], filled: 0, complete: false }
    accState = new Map()
  }

  notes.forEach((n, noteIndex) => {
    let remaining = Math.round(n.quarters * UNITS_PER_QUARTER)
    let first = true
    const spelling = n.midi === null ? null : spell(n.midi, fifths)
    while (remaining >= 2) {
      const room = bar - cur.filled
      const chunk = Math.min(room, remaining)
      const parts: [number, DurationName, boolean][] = n.triplet !== undefined && n.value
        ? [[DURATIONS[n.value] * UNITS_PER_QUARTER * 2 / 3, n.value, false]]
        : splitUnits(chunk)
      const filledBefore = cur.filled
      parts.forEach(([units, value, dotted], i) => {
        const isFirst = first && i === 0
        const isLast = remaining - chunk < 2 && i === parts.length - 1
        const pitched = spelling !== null
        let accidental: AccidentalSign | null = null
        if (spelling && isFirst) {
          const k = `${spelling.letter}/${spelling.octave}`
          const current = accState.get(k) ?? keyAlter(fifths, spelling.letter)
          if (current !== spelling.alter) accidental = SIGN[spelling.alter]
          accState.set(k, spelling.alter)
        }
        // (A tied continuation prints no accidental and does not change the measure's accidental state.)
        cur.pieces.push({
          triplet: n.triplet,
          noteIndex,
          midi: n.midi,
          value,
          dotted,
          units,
          start: cur.filled,
          tieStart: pitched && !isLast,
          tieStop: pitched && !isFirst,
          spelling,
          accidental,
        })
        cur.filled += units
      })
      // A chunk that could not be written exactly (odd unit left over) still advances time.
      cur.filled = filledBefore + chunk
      first = false
      remaining -= chunk
      if (cur.filled >= bar) closeMeasure()
    }
  })
  if (cur.pieces.length > 0) closeMeasure()
  return measures
}

/** Treble unless the melody sits mostly below middle C's neighbourhood. */
export function autoClef(midis: (number | null)[]): 'treble' | 'bass' {
  const p = midis.filter((m): m is number => m !== null)
  if (p.length === 0) return 'treble'
  const avg = p.reduce((a, b) => a + b, 0) / p.length
  return avg < 57 ? 'bass' : 'treble'
}

/** Diatonic index of the top staff line for a clef (treble F5, bass A3). */
export function topLineDiatonic(clef: 'treble' | 'bass'): number {
  return clef === 'treble' ? 38 : 26
}
