import { useEffect, useState } from 'react'
import { errorMessage, getLineNotes } from '../../api/client'
import type { MatchedNote, NoteOut, SearchResult } from '../../api/types'
import { useInView } from '../../hooks/useInView'
import { isBlackKey, midiToName } from '../../lib/music'

const CONTEXT_MEASURES = 2

function noteKey(n: { midi: number; onset: number }): string {
  return `${n.midi}@${n.onset.toFixed(3)}`
}

interface RollProps {
  notes: NoteOut[]
  matched: MatchedNote[]
}

/** SVG piano roll: time left→right, pitch bottom→top, matched notes highlighted, bar lines from the notes' measures. */
export function PianoRoll({ notes, matched }: RollProps) {
  const all = notes.length ? notes : matched
  if (all.length === 0) return <p className="muted small">No notes in this range.</p>
  const matchedKeys = new Set(matched.map(noteKey))
  const t0 = Math.min(...all.map((n) => n.onset))
  const t1 = Math.max(...all.map((n) => n.onset + n.duration))
  const lo = Math.min(...all.map((n) => n.midi)) - 2
  const hi = Math.max(...all.map((n) => n.midi)) + 2
  const rowH = 7
  const pxPerQ = 28
  const width = Math.max(200, (t1 - t0) * pxPerQ)
  const height = (hi - lo + 1) * rowH
  const x = (t: number) => (t - t0) * pxPerQ
  const y = (m: number) => (hi - m) * rowH

  // Bar lines: each measure's start = onset - beat of any note in it.
  const barStarts = new Map<number, number>()
  for (const n of all) if (!barStarts.has(n.measure)) barStarts.set(n.measure, n.onset - n.beat)

  const mStart = matched.length ? Math.min(...matched.map((n) => n.onset)) : null
  const mEnd = matched.length ? Math.max(...matched.map((n) => n.onset + n.duration)) : null

  const rows = []
  for (let m = lo; m <= hi; m++)
    rows.push(<rect key={m} x={0} y={y(m)} width={width} height={rowH} className={isBlackKey(m) ? 'pr-row black' : 'pr-row'} />)

  return (
    <div className="piano-roll-scroll">
      <svg
        className="piano-roll"
        viewBox={`0 0 ${width} ${height + 14}`}
        width="100%"
        preserveAspectRatio="none"
        style={{ minWidth: Math.min(width, 640), height: height + 14 }}
        role="img"
        aria-label="Piano roll of the matched passage"
      >
        {rows}
        {mStart !== null && mEnd !== null && (
          <rect x={x(mStart)} y={0} width={x(mEnd) - x(mStart)} height={height} className="pr-span" />
        )}
        {[...barStarts.entries()].map(([measure, t]) => (
          <g key={measure}>
            <line x1={x(t)} x2={x(t)} y1={0} y2={height} className="pr-bar" />
            <text x={x(t) + 2} y={height + 11} className="pr-label">
              {measure}
            </text>
          </g>
        ))}
        {all.map((n, i) => (
          <rect
            key={i}
            x={x(n.onset) + 0.5}
            y={y(n.midi) + 0.5}
            width={Math.max(2, n.duration * pxPerQ - 1)}
            height={rowH - 1}
            rx={1.5}
            className={matchedKeys.has(noteKey(n)) ? 'pr-note matched' : 'pr-note'}
          >
            <title>{`${midiToName(n.midi)} · m. ${n.measure}, beat ${+(n.beat + 1).toFixed(2)}`}</title>
          </rect>
        ))}
      </svg>
    </div>
  )
}

/** Loads the matched line around the span (±2 measures) and shows it as a piano roll. */
export function PianoRollExcerpt({ result }: { result: SearchResult }) {
  const { ref, inView } = useInView<HTMLDivElement>()
  const [notes, setNotes] = useState<NoteOut[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const { song, line, span } = result

  useEffect(() => {
    if (!inView) return
    let cancelled = false
    getLineNotes(song.id, line.lineId, {
      fromMeasure: Math.max(1, span.startMeasure - CONTEXT_MEASURES),
      toMeasure: span.endMeasure + CONTEXT_MEASURES,
    })
      .then((r) => !cancelled && setNotes(r.notes))
      .catch((e) => !cancelled && setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [inView, song.id, line.lineId, span.startMeasure, span.endMeasure])

  return (
    <div ref={ref} className="excerpt">
      {error && <p className="muted tiny-text">Couldn’t load surrounding notes ({error}); showing the matched notes only.</p>}
      {notes === null && !error ? (
        <div className="skeleton short" aria-label="Loading notes" />
      ) : (
        <PianoRoll notes={notes ?? []} matched={result.matchedNotes} />
      )}
    </div>
  )
}
