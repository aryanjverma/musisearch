import { describe, expect, it } from 'vitest'
import { isTypingTarget, mapKey, SHORTCUTS } from './keymap'

const key = (code: string, extra: Partial<Parameters<typeof mapKey>[0]> = {}) => mapKey({ code, key: '', ...extra })

describe('MuseScore keymap', () => {
  it('maps letters A–G to note entry (C = 0 … B = 6)', () => {
    expect(key('KeyC')).toEqual({ type: 'letter', letter: 0 })
    expect(key('KeyD')).toEqual({ type: 'letter', letter: 1 })
    expect(key('KeyE')).toEqual({ type: 'letter', letter: 2 })
    expect(key('KeyF')).toEqual({ type: 'letter', letter: 3 })
    expect(key('KeyG')).toEqual({ type: 'letter', letter: 4 })
    expect(key('KeyA')).toEqual({ type: 'letter', letter: 5 })
    expect(key('KeyB')).toEqual({ type: 'letter', letter: 6 })
    // The produced character wins over the physical key (AZERTY: the KeyQ key types "a").
    expect(key('KeyQ', { key: 'a' })).toEqual({ type: 'letter', letter: 5 })
    expect(key('KeyH')).toBeNull()
    expect(key('KeyW')).toBeNull() // old piano-row keys are gone
  })

  it('has no note-input mode key; Esc is still mapped', () => {
    expect(key('KeyN')).toBeNull()
    expect(key('KeyN', { key: 'n' })).toBeNull()
    expect(key('Escape')).toEqual({ type: 'escape' })
  })

  it('maps 1–7 to 64th … whole and 0 to rest', () => {
    expect(key('Digit1')).toEqual({ type: 'duration', name: 'sixtyFourth' })
    expect(key('Digit2')).toEqual({ type: 'duration', name: 'thirtySecond' })
    expect(key('Digit3')).toEqual({ type: 'duration', name: 'sixteenth' })
    expect(key('Digit4')).toEqual({ type: 'duration', name: 'eighth' })
    expect(key('Digit5')).toEqual({ type: 'duration', name: 'quarter' })
    expect(key('Digit6')).toEqual({ type: 'duration', name: 'half' })
    expect(key('Digit7')).toEqual({ type: 'duration', name: 'whole' })
    expect(key('Numpad5')).toEqual({ type: 'duration', name: 'quarter' })
    expect(key('Digit8')).toBeNull()
    expect(key('Digit0')).toEqual({ type: 'rest' })
    expect(key('Numpad0')).toEqual({ type: 'rest' })
    expect(key('Period')).toEqual({ type: 'dot' })
  })

  it('maps arrows: semitone, octave, caret', () => {
    expect(key('ArrowUp')).toEqual({ type: 'transpose', semitones: 1 })
    expect(key('ArrowDown')).toEqual({ type: 'transpose', semitones: -1 })
    expect(key('ArrowUp', { ctrlKey: true })).toEqual({ type: 'transpose', semitones: 12 })
    expect(key('ArrowDown', { metaKey: true })).toEqual({ type: 'transpose', semitones: -12 })
    expect(key('ArrowLeft')).toEqual({ type: 'left', extend: false })
    expect(key('ArrowRight')).toEqual({ type: 'right', extend: false })
    expect(key('ArrowLeft', { shiftKey: true })).toEqual({ type: 'left', extend: true })
    expect(key('ArrowRight', { shiftKey: true })).toEqual({ type: 'right', extend: true })
    expect(key('End', { shiftKey: true })).toEqual({ type: 'end', extend: true })
    expect(key('KeyA', { ctrlKey: true, key: 'a' })).toEqual({ type: 'selectAll' })
  })

  it('maps accidentals, deletion, play and search', () => {
    expect(key('Equal', { shiftKey: true, key: '+' })).toEqual({ type: 'accidental', kind: 'sharp' })
    expect(key('NumpadAdd')).toEqual({ type: 'accidental', kind: 'sharp' })
    expect(key('Minus')).toEqual({ type: 'accidental', kind: 'flat' })
    expect(key('Equal')).toEqual({ type: 'accidental', kind: 'natural' })
    expect(key('Backspace')).toEqual({ type: 'backspace' })
    expect(key('Delete')).toEqual({ type: 'delete' })
    expect(key('Space')).toEqual({ type: 'play' })
    expect(key('Enter')).toEqual({ type: 'search' })
  })

  it('maps Ctrl/Cmd+Z to undo and Ctrl+Shift+Z / Ctrl+Y to redo', () => {
    expect(key('KeyZ', { ctrlKey: true, key: 'z' })).toEqual({ type: 'undo' })
    expect(key('KeyZ', { metaKey: true, key: 'z' })).toEqual({ type: 'undo' })
    expect(key('KeyZ', { ctrlKey: true, shiftKey: true, key: 'Z' })).toEqual({ type: 'redo' })
    expect(key('KeyY', { ctrlKey: true, key: 'y' })).toEqual({ type: 'redo' })
  })

  it('leaves other modifier shortcuts, Shift+letters and auto-repeat alone', () => {
    expect(key('KeyC', { metaKey: true, key: 'c' })).toBeNull()
    expect(key('KeyA', { altKey: true })).toBeNull()
    expect(key('KeyA', { shiftKey: true, key: 'A' })).toBeNull()
    expect(key('Digit3', { shiftKey: true, key: '#' })).toBeNull()
    expect(key('KeyA', { repeat: true })).toBeNull()
    expect(key('ArrowUp', { repeat: true })).toEqual({ type: 'transpose', semitones: 1 })
  })

  it('documents every command in the shortcut list', () => {
    const text = SHORTCUTS.map((s) => s.action).join(' ')
    for (const word of ['triplet', 'Undo', 'Redo', 'Rest', 'dot', 'octave', 'Search', 'Play']) {
      expect(text.toLowerCase()).toContain(word.toLowerCase())
    }
  })

  it('detects text-entry targets', () => {
    const el = (tagName: string, extra: Record<string, unknown> = {}) => ({ tagName, isContentEditable: false, ...extra }) as unknown as EventTarget
    expect(isTypingTarget(el('INPUT', { type: 'number' }))).toBe(true)
    expect(isTypingTarget(el('INPUT', { type: 'text' }))).toBe(true)
    expect(isTypingTarget(el('INPUT', { type: 'checkbox' }))).toBe(false)
    expect(isTypingTarget(el('TEXTAREA'))).toBe(true)
    expect(isTypingTarget(el('SELECT'))).toBe(true)
    expect(isTypingTarget(el('DIV', { isContentEditable: true }))).toBe(true)
    expect(isTypingTarget(el('BUTTON'))).toBe(false)
    expect(isTypingTarget(null)).toBe(false)
  })
})
