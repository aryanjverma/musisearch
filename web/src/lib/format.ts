import type { LineInfo, SongSummary, Span } from '../api/types'
import { keySigName, timeSigName } from './music'

function staffName(staff: number): string {
  if (staff === 1) return 'Right hand (staff 1)'
  if (staff === 2) return 'Left hand (staff 2)'
  return `Staff ${staff}`
}

/**
 * Where in the score a line comes from, e.g. "Right hand (staff 1) · top line", "Left hand (staff 2) · bass",
 * "Voice 2", "Track 3 · top line".
 */
/** A part name worth showing: not an auto id like "P1" and not the piano itself (its staves say more). */
function instrumentPart(part: string | null): string | null {
  if (!part || /^P\d+$/i.test(part) || /piano|klavier|pianoforte|right hand|left hand/i.test(part)) return null
  return part
}

export function lineLabel(line: LineInfo): string {
  const inst = instrumentPart(line.part)
  const where = inst
    ? line.staff !== null && line.staff > 1
      ? `${inst} (staff ${line.staff})`
      : inst
    : line.staff !== null
      ? staffName(line.staff)
      : line.track !== null
        ? `Track ${line.track}`
        : null
  switch (line.kind) {
    case 'skyline':
      if (line.part === null && line.staff === null && line.track === null) return 'Top line · all instruments'
      return where ? `${where} · top line` : 'Top line'
    case 'bass':
      return where ? `${where} · bass` : 'Bass'
    case 'voice': {
      const v = `Voice ${line.voice ?? '1'}`
      return where ? `${v} · ${where}` : v
    }
  }
}

/** "Solo piano", or the instrument families ("Strings, woodwinds"); empty when unknown. */
export function instrumentLabel(instruments: string[] | undefined): string {
  if (!instruments?.length) return ''
  if (instruments.includes('solo piano')) return 'Solo piano'
  const s = instruments.filter((i) => i !== 'other').join(', ')
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : ''
}

/** "m. 5–8", or "m. 5" for a one-measure span. Uses the score's own measure numbers when available. */
export function measureRange(span: Span): string {
  const a = span.startMeasureLabel || String(span.startMeasure)
  const b = span.endMeasureLabel || String(span.endMeasure)
  return a === b ? `m. ${a}` : `m. ${a}–${b}`
}

export function transpositionLabel(t: number): string {
  if (t === 0) return 'Original key'
  const abs = Math.abs(t)
  if (abs % 12 === 0) {
    const oct = abs / 12
    return `Same key · ${oct} octave${oct === 1 ? '' : 's'} ${t > 0 ? 'higher' : 'lower'}`
  }
  return `${t > 0 ? '+' : '−'}${abs} semitone${abs === 1 ? '' : 's'}`
}

export function percent(x: number): string {
  return `${Math.round(Math.max(0, Math.min(1, x)) * 100)}%`
}

export function songKeyName(song: SongSummary): string | null {
  return song.keyName ?? (song.key ? keySigName(song.key) : null)
}

export function songMetaBits(song: SongSummary): string[] {
  const bits: string[] = []
  const k = songKeyName(song)
  if (k) bits.push(k)
  if (song.timeSignature) bits.push(timeSigName(song.timeSignature))
  if (song.tempoBpm !== null) bits.push(`♩ = ${Math.round(song.tempoBpm)}`)
  return bits
}
