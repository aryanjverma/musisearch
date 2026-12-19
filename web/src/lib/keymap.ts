import type { DurationName } from './music'
import type { AccidentalKind } from './pitch'

/** MuseScore note-value keys: 1 = 64th … 7 = whole. */
const DURATION_DIGITS: DurationName[] = ['sixtyFourth', 'thirtySecond', 'sixteenth', 'eighth', 'quarter', 'half', 'whole']

export type KeyCommand =
  | { type: 'toggleInput' }
  | { type: 'escape' }
  /** 0..6 = C..B */
  | { type: 'letter'; letter: number }
  | { type: 'duration'; name: DurationName }
  | { type: 'dot' }
  | { type: 'triplet' }
  | { type: 'rest' }
  | { type: 'transpose'; semitones: number }
  | { type: 'accidental'; kind: AccidentalKind }
  | { type: 'left' }
  | { type: 'right' }
  | { type: 'backspace' }
  | { type: 'delete' }
  | { type: 'undo' }
  | { type: 'redo' }
  | { type: 'play' }
  | { type: 'search' }

/** The subset of KeyboardEvent the keymap looks at. */
export interface KeyInput {
  code: string
  key: string
  ctrlKey?: boolean
  metaKey?: boolean
  shiftKey?: boolean
  altKey?: boolean
  repeat?: boolean
}

const LETTER_INDEX: Record<string, number> = { c: 0, d: 1, e: 2, f: 3, g: 4, a: 5, b: 6 }

/** Letter typed: the produced character (keyboard-layout aware), falling back to the physical key. */
function charOf(e: KeyInput): string {
  if (e.key.length === 1) return e.key.toLowerCase()
  return /^Key[A-Z]$/.test(e.code) ? e.code.slice(3).toLowerCase() : ''
}

function digitOf(code: string): number | null {
  const m = /^(?:Digit|Numpad)(\d)$/.exec(code)
  return m ? Number(m[1]) : null
}

/** Map a key press to an editor command (MuseScore note-input shortcuts), or null if it isn't a shortcut. */
export function mapKey(e: KeyInput): KeyCommand | null {
  const mod = !!(e.ctrlKey || e.metaKey)
  if (e.altKey) return null

  if (mod) {
    if (e.ctrlKey && digitOf(e.code) === 3 && !e.shiftKey) return e.repeat ? null : { type: 'triplet' }
    const k = e.key.toLowerCase()
    if (e.code === 'KeyZ' || k === 'z') return e.shiftKey ? { type: 'redo' } : { type: 'undo' }
    if ((e.code === 'KeyY' || k === 'y') && !e.shiftKey) return { type: 'redo' }
    if (e.code === 'ArrowUp') return { type: 'transpose', semitones: 12 }
    if (e.code === 'ArrowDown') return { type: 'transpose', semitones: -12 }
    return null // leave other browser shortcuts (copy, reload, ...) alone
  }

  switch (e.code) {
    case 'ArrowUp':
      return { type: 'transpose', semitones: 1 }
    case 'ArrowDown':
      return { type: 'transpose', semitones: -1 }
    case 'ArrowLeft':
      return { type: 'left' }
    case 'ArrowRight':
      return { type: 'right' }
    case 'Backspace':
      return { type: 'backspace' }
    case 'Delete':
      return { type: 'delete' }
    case 'Escape':
      return { type: 'escape' }
    case 'Space':
      return e.repeat ? null : { type: 'play' }
    case 'Enter':
    case 'NumpadEnter':
      return e.repeat ? null : { type: 'search' }
    case 'Period':
    case 'NumpadDecimal':
      return e.shiftKey ? null : { type: 'dot' }
    case 'NumpadAdd':
      return { type: 'accidental', kind: 'sharp' }
    case 'NumpadSubtract':
      return { type: 'accidental', kind: 'flat' }
    case 'Equal':
      return { type: 'accidental', kind: e.shiftKey ? 'sharp' : 'natural' } // "+" is Shift+=
    case 'Minus':
      return e.shiftKey ? null : { type: 'accidental', kind: 'flat' }
  }

  if (e.shiftKey) return null // Shift+letter / Shift+digit are chord / tuplet commands in MuseScore — not used here

  const digit = digitOf(e.code)
  if (digit !== null) {
    if (digit === 0) return e.repeat ? null : { type: 'rest' }
    if (digit <= 7) return { type: 'duration', name: DURATION_DIGITS[digit - 1] }
    return null
  }

  const ch = charOf(e)
  if (ch === 'n') return e.repeat ? null : { type: 'toggleInput' }
  if (ch in LETTER_INDEX) return e.repeat ? null : { type: 'letter', letter: LETTER_INDEX[ch] }
  return null
}

const TEXT_INPUT_TYPES = new Set([
  'text', 'search', 'number', 'email', 'password', 'tel', 'url', 'date', 'time', 'datetime-local', 'month', 'week',
])

/** True when keyboard focus is somewhere the user is typing text, so shortcuts must not fire. */
export function isTypingTarget(el: EventTarget | null): boolean {
  if (!el || typeof (el as HTMLElement).tagName !== 'string') return false
  const h = el as HTMLElement
  if (h.isContentEditable) return true
  const tag = h.tagName
  if (tag === 'TEXTAREA' || tag === 'SELECT') return true
  if (tag === 'INPUT') return TEXT_INPUT_TYPES.has(((h as HTMLInputElement).type || 'text').toLowerCase())
  return false
}

/** Shortcut reference shown in the UI. */
export const SHORTCUTS: { keys: string[][]; action: string }[] = [
  { keys: [['N']], action: 'Toggle note-input mode' },
  { keys: [['Esc']], action: 'Leave note-input mode / deselect' },
  { keys: [['A'], ['B'], ['C'], ['D'], ['E'], ['F'], ['G']], action: 'Enter that note (closest octave, key signature applied); replaces a selected note’s pitch' },
  { keys: [['1'], ['7']], action: '64th, 32nd, 16th, 8th, quarter, half, whole' },
  { keys: [['.']], action: 'Toggle dot' },
  { keys: [['Ctrl', '3']], action: 'Enter three triplet notes; group must fit before the bar line; deleting a member turns it into a rest' },
  { keys: [['0']], action: 'Rest (replaces a selected note)' },
  { keys: [['↑'], ['↓']], action: 'Selected / last note up / down a semitone' },
  { keys: [['Ctrl', '↑'], ['Ctrl', '↓']], action: 'Up / down an octave' },
  { keys: [['+'], ['-'], ['=']], action: 'Sharp / flat / natural' },
  { keys: [['←'], ['→']], action: 'Move caret / selection' },
  { keys: [['Backspace']], action: 'Delete selected note, or the note before the caret' },
  { keys: [['Del']], action: 'Delete selected note, or the note after the caret' },
  { keys: [['Ctrl', 'Z']], action: 'Undo' },
  { keys: [['Ctrl', 'Y'], ['Ctrl', 'Shift', 'Z']], action: 'Redo' },
  { keys: [['Space']], action: 'Play / stop' },
  { keys: [['Enter']], action: 'Search' },
]
