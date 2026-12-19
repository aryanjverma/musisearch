import type { QueryNote, TimeSig } from '../api/types'
import { measureQuarters, pitchClass } from './music'

/** Divisions per quarter note. 32 lets us write dotted 64ths (3/32 quarter) exactly. */
const DIVISIONS = 32

const STEPS: { step: string; alter: number }[] = [
  { step: 'C', alter: 0 },
  { step: 'C', alter: 1 },
  { step: 'D', alter: 0 },
  { step: 'D', alter: 1 },
  { step: 'E', alter: 0 },
  { step: 'F', alter: 0 },
  { step: 'F', alter: 1 },
  { step: 'G', alter: 0 },
  { step: 'G', alter: 1 },
  { step: 'A', alter: 0 },
  { step: 'A', alter: 1 },
  { step: 'B', alter: 0 },
]

/** Writable note values (quarters), longest first: [quarters, type, dotted]. */
const VALUES: [number, string, boolean][] = [
  [4, 'whole', false],
  [3, 'half', true],
  [2, 'half', false],
  [1.5, 'quarter', true],
  [1, 'quarter', false],
  [0.75, 'eighth', true],
  [0.5, 'eighth', false],
  [0.375, '16th', true],
  [0.25, '16th', false],
  [0.1875, '32nd', true],
  [0.125, '32nd', false],
  [0.09375, '64th', true],
  [0.0625, '64th', false],
]

/** Split a length (quarters) into writable note values, greedily. */
export function decompose(quarters: number): [number, string, boolean][] {
  const out: [number, string, boolean][] = []
  let rest = Math.round(quarters * DIVISIONS) / DIVISIONS
  while (rest > 1e-6) {
    const v = VALUES.find(([q]) => q <= rest + 1e-6)
    if (!v) break
    out.push(v)
    rest -= v[0]
  }
  return out
}

function noteXml(midi: number | null, value: [number, string, boolean], tieStart: boolean, tieStop: boolean): string {
  const [q, type, dotted] = value
  const dur = Math.round(q * DIVISIONS)
  const parts: string[] = ['<note>']
  if (midi === null) {
    parts.push('<rest/>')
  } else {
    const { step, alter } = STEPS[pitchClass(midi)]
    const octave = Math.floor(midi / 12) - 1
    parts.push(`<pitch><step>${step}</step>${alter ? `<alter>${alter}</alter>` : ''}<octave>${octave}</octave></pitch>`)
  }
  parts.push(`<duration>${dur}</duration>`)
  if (tieStop) parts.push('<tie type="stop"/>')
  if (tieStart) parts.push('<tie type="start"/>')
  parts.push(`<type>${type}</type>`)
  if (dotted) parts.push('<dot/>')
  if (midi !== null && STEPS[pitchClass(midi)].alter) parts.push('<accidental>sharp</accidental>')
  if (tieStart || tieStop) {
    parts.push('<notations>')
    if (tieStop) parts.push('<tied type="stop"/>')
    if (tieStart) parts.push('<tied type="start"/>')
    parts.push('</notations>')
  }
  parts.push('</note>')
  return parts.join('')
}

export interface MusicXmlOptions {
  timeSig?: TimeSig
  title?: string
  /** Key signature in fifths (only written, pitches are always spelled with sharps) */
  fifths?: number
  tempo?: number
}

/**
 * Build a single-part MusicXML document from a monophonic note sequence. Notes that cross a bar line are split and tied,
 * and the last measure is filled with rests.
 */
export function notesToMusicXml(notes: QueryNote[], opts: MusicXmlOptions = {}): string {
  const ts = opts.timeSig ?? { beats: 4, beatType: 4 }
  const barLen = measureQuarters(ts)
  const pitched = notes.filter((n) => n.midi !== null).map((n) => n.midi as number)
  const avg = pitched.length ? pitched.reduce((a, b) => a + b, 0) / pitched.length : 64
  const clef = avg < 57 ? '<clef><sign>F</sign><line>4</line></clef>' : '<clef><sign>G</sign><line>2</line></clef>'

  const measures: string[][] = [[]]
  let pos = 0 // quarters into the current measure
  for (const n of notes) {
    let remaining = n.duration
    let first = true
    while (remaining > 1e-6) {
      const room = barLen - pos
      const chunk = Math.min(room, remaining)
      const pieces = decompose(chunk)
      pieces.forEach((v, i) => {
        const isFirst = first && i === 0
        const isLast = remaining - chunk < 1e-6 && i === pieces.length - 1
        const tied = n.midi !== null
        measures[measures.length - 1].push(noteXml(n.midi, v, tied && !isLast, tied && !isFirst))
      })
      first = false
      remaining -= chunk
      pos += chunk
      if (pos >= barLen - 1e-6) {
        pos = 0
        measures.push([])
      }
    }
  }
  if (measures[measures.length - 1].length === 0) measures.pop()
  if (pos > 1e-6) for (const v of decompose(barLen - pos)) measures[measures.length - 1].push(noteXml(null, v, false, false))
  if (measures.length === 0) measures.push(decompose(barLen).map((v) => noteXml(null, v, false, false)))

  const body = measures
    .map((m, i) => {
      const attrs =
        i === 0
          ? `<attributes><divisions>${DIVISIONS}</divisions><key><fifths>${opts.fifths ?? 0}</fifths></key>` +
            `<time><beats>${ts.beats}</beats><beat-type>${ts.beatType}</beat-type></time>${clef}</attributes>` +
            (opts.tempo ? `<sound tempo="${opts.tempo}"/>` : '')
          : ''
      return `<measure number="${i + 1}">${attrs}${m.join('')}</measure>`
    })
    .join('')

  const title = opts.title ? `<work><work-title>${escapeXml(opts.title)}</work-title></work>` : ''
  return (
    '<?xml version="1.0" encoding="UTF-8"?>' +
    '<score-partwise version="3.1">' +
    title +
    '<part-list><score-part id="P1"><part-name></part-name></score-part></part-list>' +
    `<part id="P1">${body}</part></score-partwise>`
  )
}

function escapeXml(s: string): string {
  return s.replace(/[<>&"']/g, (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;', '"': '&quot;', "'": '&apos;' })[c] as string)
}
