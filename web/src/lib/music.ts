import type { KeySig, TimeSig } from '../api/types'

/** Base note values, keyed by their name. Values are lengths in quarter notes. */
export const DURATIONS = {
  whole: 4,
  half: 2,
  quarter: 1,
  eighth: 0.5,
  sixteenth: 0.25,
  thirtySecond: 0.125,
  sixtyFourth: 0.0625,
} as const

export type DurationName = keyof typeof DURATIONS

export const TRIPLET_VALUES: DurationName[] = ['half', 'quarter', 'eighth', 'sixteenth']

/** Longest first. */
export const DURATION_ORDER: DurationName[] = ['whole', 'half', 'quarter', 'eighth', 'sixteenth', 'thirtySecond', 'sixtyFourth']

export const DURATION_LABEL: Record<DurationName, string> = {
  whole: 'Whole',
  half: 'Half',
  quarter: 'Quarter',
  eighth: 'Eighth',
  sixteenth: 'Sixteenth',
  thirtySecond: '32nd',
  sixtyFourth: '64th',
}

/** Short text used in compact labels. */
export const DURATION_SHORT: Record<DurationName, string> = {
  whole: '1',
  half: '1/2',
  quarter: '1/4',
  eighth: '1/8',
  sixteenth: '1/16',
  thirtySecond: '1/32',
  sixtyFourth: '1/64',
}

/** MuseScore's number-key shortcut for each note value (1 = 64th … 7 = whole). */
export const DURATION_KEY: Record<DurationName, number> = {
  sixtyFourth: 1,
  thirtySecond: 2,
  sixteenth: 3,
  eighth: 4,
  quarter: 5,
  half: 6,
  whole: 7,
}

/** Length in quarter notes of a (possibly dotted) note value. */
export function durationQuarters(name: DurationName, dotted: boolean): number {
  const base = DURATIONS[name]
  return dotted ? base * 1.5 : base
}

/** Seconds a note lasts at the given tempo (quarter = 1 beat). */
export function quartersToSeconds(quarters: number, bpm: number): number {
  return (quarters * 60) / bpm
}

/** Sum of the lengths of a sequence, in quarters. */
export function totalQuarters(items: { duration: number }[]): number {
  return items.reduce((s, n) => s + n.duration, 0)
}

const SHARP_NAMES = ['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', 'B']
const ASCII_SHARP_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B']

export function pitchClass(midi: number): number {
  return ((midi % 12) + 12) % 12
}

export function octaveOf(midi: number): number {
  return Math.floor(midi / 12) - 1
}

/** e.g. 61 -> "C♯4" */
export function midiToName(midi: number, ascii = false): string {
  const names = ascii ? ASCII_SHARP_NAMES : SHARP_NAMES
  return `${names[pitchClass(midi)]}${octaveOf(midi)}`
}

export function isBlackKey(midi: number): boolean {
  return [1, 3, 6, 8, 10].includes(pitchClass(midi))
}

export function midiToFrequency(midi: number): number {
  return 440 * Math.pow(2, (midi - 69) / 12)
}

/** Keyboard range shown on screen: C3..C6 */
export const KEYBOARD_LOW = 48
export const KEYBOARD_HIGH = 84

const MAJOR_KEYS = ['C♭', 'G♭', 'D♭', 'A♭', 'E♭', 'B♭', 'F', 'C', 'G', 'D', 'A', 'E', 'B', 'F♯', 'C♯']
const MINOR_KEYS = ['A♭', 'E♭', 'B♭', 'F', 'C', 'G', 'D', 'A', 'E', 'B', 'F♯', 'C♯', 'G♯', 'D♯', 'A♯']

/** Human name of a key signature, e.g. {fifths:-3, mode:'minor'} -> "C minor". */
export function keySigName(key: KeySig): string {
  const i = Math.max(-7, Math.min(7, key.fifths)) + 7
  if (key.mode === 'minor') return `${MINOR_KEYS[i]} minor`
  if (key.mode === 'major') return `${MAJOR_KEYS[i]} major`
  const acc = key.fifths === 0 ? 'no accidentals' : `${Math.abs(key.fifths)}${key.fifths > 0 ? '♯' : '♭'}`
  return `${MAJOR_KEYS[i]} major / ${MINOR_KEYS[i]} minor (${acc})`
}

export function timeSigName(t: TimeSig): string {
  return `${t.beats}/${t.beatType}`
}

export function sameKey(a: KeySig, b: KeySig): boolean {
  return a.fifths === b.fifths && a.mode === b.mode
}

export function sameTimeSig(a: TimeSig, b: TimeSig): boolean {
  return a.beats === b.beats && a.beatType === b.beatType
}

/** Length of one measure in quarters. */
export function measureQuarters(t: TimeSig | null): number {
  if (!t) return 4
  return (t.beats * 4) / t.beatType
}
