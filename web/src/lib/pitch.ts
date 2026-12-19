/**
 * Pitch spelling and diatonic helpers for the staff editor. The query itself only stores MIDI numbers; the key signature
 * decides how they are spelled on the staff and which pitch a letter key (A–G) enters.
 */

/** Letter names, indexed 0..6 from C. */
export const LETTERS = ['C', 'D', 'E', 'F', 'G', 'A', 'B'] as const
/** Pitch class of each natural letter. */
export const NATURAL_PC = [0, 2, 4, 5, 7, 9, 11] as const

export const MIDI_MIN = 21 // A0
export const MIDI_MAX = 108 // C8

/** Order in which sharps / flats appear in key signatures, as letter indexes. */
const SHARP_ORDER = [3, 0, 4, 1, 5, 2, 6] // F C G D A E B
const FLAT_ORDER = [6, 2, 5, 1, 4, 0, 3] // B E A D G C F

export interface Spelled {
  /** 0..6 = C..B */
  letter: number
  /** -2..2 */
  alter: number
  /** scientific octave (C4 = middle C) */
  octave: number
}

export function clampMidi(m: number): number {
  return Math.max(MIDI_MIN, Math.min(MIDI_MAX, Math.round(m)))
}

/** The alteration the key signature gives a letter (+1 sharp, -1 flat, 0). */
export function keyAlter(fifths: number, letter: number): number {
  if (fifths > 0) return SHARP_ORDER.slice(0, fifths).includes(letter) ? 1 : 0
  if (fifths < 0) return FLAT_ORDER.slice(0, -fifths).includes(letter) ? -1 : 0
  return 0
}

const mod = (a: number, n: number) => ((a % n) + n) % n

/**
 * Spell a MIDI pitch in a key: notes of the scale use the key's letters (so E♯ in F♯ major, C♭ in G♭ major); other
 * notes prefer a natural, then a sharp in sharp keys (and C major) or a flat in flat keys.
 */
export function spell(midi: number, fifths: number): Spelled {
  const pc = mod(midi, 12)
  let best: { letter: number; alter: number; cost: number } | null = null
  for (let letter = 0; letter < 7; letter++) {
    let alter = mod(pc - NATURAL_PC[letter], 12)
    if (alter > 6) alter -= 12
    if (Math.abs(alter) > 1) continue
    const ka = keyAlter(fifths, letter)
    let cost: number
    if (alter === ka) cost = 0
    else if (alter === 0) cost = 1
    else if ((alter > 0) === (fifths >= 0)) cost = 2
    else cost = 3
    if (!best || cost < best.cost) best = { letter, alter, cost }
  }
  const { letter, alter } = best as { letter: number; alter: number }
  const octave = Math.floor((midi - alter - NATURAL_PC[letter]) / 12) - 1
  return { letter, alter, octave }
}

/** Diatonic step number (C0 = 0, D0 = 1, … C4 = 28). */
export function diatonicIndex(s: { letter: number; octave: number }): number {
  return s.octave * 7 + s.letter
}

/** The pitch at a diatonic step, with the key signature's accidental applied. */
export function diatonicToMidi(d: number, fifths: number): number {
  const letter = mod(d, 7)
  const octave = Math.floor(d / 7)
  return (octave + 1) * 12 + NATURAL_PC[letter] + keyAlter(fifths, letter)
}

/**
 * MuseScore-style letter entry: the letter (with the key signature's accidental) in the octave that is closest on the
 * staff to the reference note; with no reference, the octave starting at middle C.
 */
export function letterToMidi(letter: number, fifths: number, reference: number | null): number {
  if (reference === null) return clampMidi(diatonicToMidi(4 * 7 + letter, fifths))
  const ref = diatonicIndex(spell(reference, fifths))
  // Candidate at the same letter within ±3 staff steps (7 is odd, so there is never a tie).
  let d = ref - mod(ref - letter, 7)
  if (ref - d > 3) d += 7
  return clampMidi(diatonicToMidi(d, fifths))
}

export type AccidentalKind = 'sharp' | 'flat' | 'natural'

/** Re-spell a pitch with an explicit accidental on its letter (e.g. F♯4 + natural -> F4, C4 + sharp -> C♯4). */
export function applyAccidental(midi: number, fifths: number, kind: AccidentalKind): number {
  const s = spell(midi, fifths)
  const natural = (s.octave + 1) * 12 + NATURAL_PC[s.letter]
  return clampMidi(natural + (kind === 'sharp' ? 1 : kind === 'flat' ? -1 : 0))
}

/** e.g. {letter:3, alter:1, octave:4} -> "F♯4" */
export function spelledName(s: Spelled): string {
  const acc = s.alter === 1 ? '♯' : s.alter === -1 ? '♭' : s.alter === 2 ? '𝄪' : s.alter === -2 ? '𝄫' : ''
  return `${LETTERS[s.letter]}${acc}${s.octave}`
}

export interface KeyOption {
  fifths: number
  label: string
  /** VexFlow key spec */
  vex: string
}

const MAJOR_VEX = ['Cb', 'Gb', 'Db', 'Ab', 'Eb', 'Bb', 'F', 'C', 'G', 'D', 'A', 'E', 'B', 'F#', 'C#']
const MINOR = ['A♭', 'E♭', 'B♭', 'F', 'C', 'G', 'D', 'A', 'E', 'B', 'F♯', 'C♯', 'G♯', 'D♯', 'A♯']

export const KEY_OPTIONS: KeyOption[] = MAJOR_VEX.map((vex, i) => {
  const fifths = i - 7
  const acc = fifths === 0 ? '' : ` (${Math.abs(fifths)}${fifths > 0 ? '♯' : '♭'})`
  return { fifths, vex, label: `${vex.replace('#', '♯').replace('b', '♭')} / ${MINOR[i]}m${acc}` }
})

export function keyVex(fifths: number): string {
  return MAJOR_VEX[Math.max(-7, Math.min(7, fifths)) + 7]
}
