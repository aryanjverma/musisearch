import { useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import {
  Accidental,
  BarlineType,
  Beam,
  Dot,
  Formatter,
  Renderer,
  Stave,
  StaveNote,
  StaveTie,
  Tuplet,
  Voice,
  type RenderContext,
} from 'vexflow/bravura'
import type { TimeSig } from '../../api/types'
import type { DurationName } from '../../lib/music'
import { autoClef, layoutMeasures, topLineDiatonic, type Piece } from '../../lib/notation'
import { clampMidi, diatonicIndex, diatonicToMidi, keyVex, LETTERS, spell, spelledName } from '../../lib/pitch'
import { editTarget, noteQuarters, type ClefSetting, type EditorNote } from '../../state/queryReducer'

/** Pixels per VexFlow unit (VexFlow draws a 10-unit staff space); shrinks down to MIN_SCALE to fit a dense measure. */
const SCALE = 1.35
const MIN_SCALE = 0.9
const SPACE = 10
const HALF = SPACE / 2
/** Height of one system (stave with 4 spaces of headroom above and below). */
const SYSTEM_H = 125
/** The stave's top line sits this far below the stave's y. */
const TOP_LINE_OFFSET = 4 * SPACE
const MARGIN_X = 6
/** Extra room after the last note for the caret and ghost note. */
const END_ROOM = 46
const EMPTY_MEASURE_W = 90
/** Ledger lines reachable with the mouse, above and below the staff. */
const LEDGER_REACH = 6

const SELECT_COLOR = '#1a6cff'
const PLAY_COLOR = '#e8590c'

const VEX_DURATION: Record<DurationName, string> = {
  whole: 'w',
  half: 'h',
  quarter: 'q',
  eighth: '8',
  sixteenth: '16',
  thirtySecond: '32',
  sixtyFourth: '64',
}

/** Heuristic minimum width of a written note (VexFlow units). */
const BASE_W: Record<DurationName, number> = {
  whole: 46,
  half: 38,
  quarter: 32,
  eighth: 28,
  sixteenth: 25,
  thirtySecond: 24,
  sixtyFourth: 24,
}

type Clef = 'treble' | 'bass'

interface SystemGeo {
  /** y of the top staff line */
  top: number
  clef: Clef
}

interface PieceGeo {
  noteIndex: number
  system: number
  x: number
  y: number
  w: number
  h: number
  /** left edge including accidentals */
  left: number
  /** right edge including dots */
  right: number
}

interface Geo {
  /** pixels per unit */
  scale: number
  width: number
  height: number
  systems: SystemGeo[]
  pieces: PieceGeo[]
  /** where the caret goes when it is after the last note */
  end: { system: number; x: number }
}

let fontPromise: Promise<void> | null = null
function whenMusicFontReady(): Promise<void> {
  fontPromise ??= document.fonts.load('40px Bravura').then(
    () => undefined,
    () => undefined,
  )
  return fontPromise
}

interface EngraveInput {
  notes: { midi: number | null; quarters: number; triplet?: number; value?: DurationName }[]
  keyFifths: number
  timeSig: TimeSig
  clef: Clef
  width: number
  colorOf: (noteIndex: number) => string | null
}

function pieceWidth(p: Piece): number {
  return BASE_W[p.value] + (p.dotted ? 8 : 0) + (p.accidental ? (p.accidental.length > 1 ? 18 : 12) : 0)
}

function makeNote(p: Piece, clef: Clef): StaveNote {
  const rest = p.midi === null || !p.spelling
  const key = rest
    ? clef === 'treble'
      ? 'b/4'
      : 'd/3'
    : `${LETTERS[p.spelling!.letter].toLowerCase()}/${p.spelling!.octave}`
  const note = new StaveNote({
    keys: [key],
    duration: VEX_DURATION[p.value] + (rest ? 'r' : ''),
    dots: p.dotted ? 1 : 0,
    clef,
    autoStem: true,
  })
  if (!rest && p.accidental) note.addModifier(new Accidental(p.accidental), 0)
  if (p.dotted) Dot.buildAndAttach([note], { all: true })
  return note
}

/** Attach tuplets before formatting: this also scales VexFlow ticks by 2/3. */
function tripletObjects(pieces: Piece[], notes: StaveNote[]) {
  const groups = new Map<number, StaveNote[]>()
  pieces.forEach((p, i) => {
    if (p.triplet !== undefined) groups.set(p.triplet, [...(groups.get(p.triplet) ?? []), notes[i]])
  })
  return [...groups.values()].map((group) => new Tuplet(group, { numNotes: 3, notesOccupied: 2, bracketed: true }))
}

function measureBeams(pieces: Piece[], notes: StaveNote[], ts: string) {
  const beams: Beam[] = []
  let normal: StaveNote[] = []
  const flush = () => {
    beams.push(...Beam.generateBeams(normal, { groups: Beam.getDefaultBeamGroups(ts), beamRests: false }))
    normal = []
  }
  const groups = new Map<number, StaveNote[]>()
  pieces.forEach((p, i) => {
    if (p.triplet === undefined) normal.push(notes[i])
    else flush()
    if (p.triplet !== undefined && (p.value === 'eighth' || p.value === 'sixteenth')) {
      groups.set(p.triplet, [...(groups.get(p.triplet) ?? []), notes[i]])
    }
  })
  flush()
  for (const group of groups.values()) beams.push(...Beam.generateBeams(group, { beamRests: true }))
  return beams
}

/** Draw the whole staff with VexFlow into `host` and return the geometry needed for hit-testing. */
function engrave(host: HTMLDivElement, input: EngraveInput): Geo {
  const { keyFifths, timeSig, clef, colorOf } = input
  const measures = layoutMeasures(input.notes, timeSig, keyFifths)
  const last = measures[measures.length - 1]
  const trailingEmpty = !last || last.complete
  const tsSpec = `${timeSig.beats}/${timeSig.beatType}`

  // Header widths (clef + key, and the time signature on the first system).
  const probe = (withTime: boolean) => {
    const s = new Stave(0, 0, 500).addClef(clef).addKeySignature(keyVex(keyFifths))
    if (withTime) s.addTimeSignature(tsSpec)
    return s.getNoteStartX() + 8
  }
  const headFirst = probe(true)
  const headOther = probe(false)

  interface M {
    pieces: Piece[]
    content: number
    complete: boolean
    trailing: boolean
  }
  const voiceFor = (notes: StaveNote[]) =>
    new Voice({ numBeats: timeSig.beats, beatValue: timeSig.beatType }).setMode(Voice.Mode.SOFT).addTickables(notes)
  /** VexFlow's own minimum width for a measure's notes (measured on throwaway notes). */
  const minWidth = (pieces: Piece[]) => {
    if (pieces.length === 0) return 0
    try {
      const notes = pieces.map((p) => makeNote(p, clef))
      tripletObjects(pieces, notes)
      measureBeams(pieces, notes, tsSpec)
      const v = voiceFor(notes)
      return new Formatter().joinVoices([v]).preCalculateMinTotalWidth([v])
    } catch {
      return 0
    }
  }
  const ms: M[] = measures.map((m, i) => {
    const heuristic = m.pieces.reduce((s, p) => s + pieceWidth(p), 0)
    const content = Math.max(60, heuristic + 16, minWidth(m.pieces) * 1.3 + 24)
    return {
      pieces: m.pieces,
      content: content + (i === measures.length - 1 && !m.complete ? END_ROOM : 0),
      complete: m.complete,
      trailing: false,
    }
  })
  if (trailingEmpty) ms.push({ pieces: [], content: EMPTY_MEASURE_W, complete: false, trailing: true })

  // Greedy line breaking. A measure wider than the editor widens the canvas (the editor scrolls sideways).
  const widest = Math.max(...ms.map((m) => m.content)) + headFirst + 2 * MARGIN_X
  const scale = Math.max(MIN_SCALE, Math.min(SCALE, input.width / widest))
  const W = Math.max(260 / scale, input.width / scale, widest)
  const avail = W - 2 * MARGIN_X
  const systems: number[][] = []
  let line: number[] = []
  let used = 0
  const headFor = () => (line.length > 0 ? 0 : systems.length === 0 ? headFirst : headOther)
  ms.forEach((m, i) => {
    if (line.length > 0 && used + m.content > avail) {
      systems.push(line)
      line = []
      used = 0
    }
    used += m.content + headFor()
    line.push(i)
  })
  if (line.length) systems.push(line)

  const height = systems.length * SYSTEM_H + 10
  host.innerHTML = ''
  const renderer = new Renderer(host, Renderer.Backends.SVG)
  renderer.resize(Math.round(W * scale), Math.round(height * scale))
  const ctx = renderer.getContext() as RenderContext
  ctx.scale(scale, scale)

  const geo: Geo = { scale, width: W, height, systems: [], pieces: [], end: { system: 0, x: MARGIN_X + headFirst } }
  const allNotes: { piece: Piece; note: StaveNote; system: number }[] = []

  systems.forEach((idxs, si) => {
    const y = si * SYSTEM_H
    const heads = idxs.map((_, j) => (j === 0 ? (si === 0 ? headFirst : headOther) : 0))
    const natural = idxs.reduce((s, mi, j) => s + ms[mi].content + heads[j], 0)
    const isLastSystem = si === systems.length - 1
    // Justify full systems; the last one keeps (roughly) natural spacing.
    const stretch = isLastSystem ? Math.min(1.25, avail / natural) : avail / natural
    let x = MARGIN_X
    geo.systems.push({ top: y + TOP_LINE_OFFSET, clef })
    idxs.forEach((mi, j) => {
      const m = ms[mi]
      let w = (m.content + heads[j]) * stretch
      // Run the staff lines across the whole editor: the open last measure takes the leftover width.
      if (isLastSystem && j === idxs.length - 1 && !m.complete) w = Math.max(w, MARGIN_X + avail - x)
      const stave = new Stave(x, y, w)
      if (j === 0) {
        stave.addClef(clef).addKeySignature(keyVex(keyFifths))
        if (si === 0) stave.addTimeSignature(tsSpec)
      }
      stave.setBegBarType(BarlineType.NONE)
      stave.setEndBarType(m.complete ? BarlineType.SINGLE : BarlineType.NONE)
      stave.setContext(ctx).draw()

      if (m.trailing) {
        geo.end = { system: si, x: stave.getNoteStartX() + 6 }
      } else {
        const notes = m.pieces.map((p) => {
          const n = makeNote(p, clef)
          const color = colorOf(p.noteIndex)
          if (color) n.setStyle({ fillStyle: color, strokeStyle: color })
          return n
        })
        const tuplets = tripletObjects(m.pieces, notes)
        const beams = measureBeams(m.pieces, notes, tsSpec)
        // Auto-beaming hides tuplet brackets by default; this editor always shows them.
        tuplets.forEach((t) => t.setBracketed(true))
        const voice = voiceFor(notes)
        notes.forEach((n) => n.setStave(stave))
        const room = stave.getNoteEndX() - stave.getNoteStartX() - 12
        const isOpenEnd = !m.complete
        const justify = isOpenEnd ? Math.max(20, Math.min(room - END_ROOM, (m.content - END_ROOM - 16) * stretch)) : room
        new Formatter().joinVoices([voice]).format([voice], justify)
        voice.draw(ctx, stave)
        beams.forEach((b) => b.setContext(ctx).draw())
        tuplets.forEach((t) => t.setContext(ctx).draw())
        m.pieces.forEach((p, k) => {
          const n = notes[k]
          const bb = n.getBoundingBox()
          let left = bb.getX()
          let right = bb.getX() + bb.getW()
          try {
            const full = n.getBoundingBox(true)
            left = Math.min(left, full.getX())
            right = Math.max(right, full.getX() + full.getW())
          } catch {
            // older builds: no modifier-aware bounding box
          }
          geo.pieces.push({ noteIndex: p.noteIndex, system: si, x: bb.getX(), y: bb.getY(), w: bb.getW(), h: bb.getH(), left, right })
          allNotes.push({ piece: p, note: n, system: si })
        })
        if (isOpenEnd && mi === ms.length - 1) {
          const lp = geo.pieces[geo.pieces.length - 1]
          geo.end = { system: si, x: (lp ? lp.right : stave.getNoteStartX()) + 8 }
        }
      }
      x += w
    })
  })

  // Ties (split in two halves when they cross a line break).
  for (let i = 0; i < allNotes.length - 1; i++) {
    const a = allNotes[i]
    const b = allNotes[i + 1]
    if (!a.piece.tieStart || !b.piece.tieStop) continue
    const ties =
      a.system === b.system
        ? [new StaveTie({ firstNote: a.note, lastNote: b.note, firstIndexes: [0], lastIndexes: [0] })]
        : [
            new StaveTie({ firstNote: a.note, lastNote: null, firstIndexes: [0], lastIndexes: [0] }),
            new StaveTie({ firstNote: null, lastNote: b.note, firstIndexes: [0], lastIndexes: [0] }),
          ]
    ties.forEach((t) => t.setContext(ctx).draw())
  }
  return geo
}

interface Props {
  notes: EditorNote[]
  selected: number | null
  /** Selected range [lo, hi]; wider than one note after Shift selection. */
  range: [number, number] | null
  cursor: number
  value: DurationName
  keyFifths: number
  timeSig: TimeSig
  clef: ClefSetting
  playingIndex: number | null
  onInsert: (midi: number) => void
  onSelect: (index: number, extend: boolean) => void
  onSetPitch: (index: number, midi: number) => void
  onPreview: (midi: number) => void
}

interface Drag {
  index: number
  pointerId: number
  startMidi: number
  noteD: number
  startD: number
  midi: number
}

/** MuseScore-like interactive staff: VexFlow engraving + an SVG overlay for the caret, ghost note and hit-testing. */
export function StaffEditor(p: Props) {
  const wrapRef = useRef<HTMLDivElement>(null)
  const hostRef = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(0)
  const [fontReady, setFontReady] = useState(false)
  const [geo, setGeo] = useState<Geo | null>(null)
  const [hover, setHover] = useState<{ system: number; d: number } | null>(null)
  const [dragShow, setDragShow] = useState<{ index: number; midi: number } | null>(null)
  const dragRef = useRef<Drag | null>(null)
  const pendingInsertRef = useRef<{ pointerId: number; midi: number } | null>(null)

  useEffect(() => {
    let alive = true
    void whenMusicFontReady().then(() => alive && setFontReady(true))
    return () => {
      alive = false
    }
  }, [])

  useEffect(() => {
    const el = wrapRef.current
    if (!el) return
    const ro = new ResizeObserver(() => setWidth(el.clientWidth))
    ro.observe(el)
    setWidth(el.clientWidth)
    return () => ro.disconnect()
  }, [])

  const clef: Clef = p.clef === 'auto' ? autoClef(p.notes.map((n) => n.midi)) : p.clef
  const shown = useMemo(
    () =>
      p.notes.map((n, i) => ({
        midi: dragShow && i === dragShow.index ? dragShow.midi : n.midi,
        quarters: noteQuarters(n),
        triplet: n.triplet,
        value: n.value,
      })),
    [p.notes, dragShow],
  )

  const { selected, playingIndex, keyFifths, timeSig } = p
  const lo = p.range?.[0] ?? -1
  const hi = p.range?.[1] ?? -1
  const highlighted = useMemo(
    () => editTarget({ notes: p.notes, selected }),
    [p.notes, selected],
  )
  useLayoutEffect(() => {
    const host = hostRef.current
    if (!host || !fontReady || width <= 0) return
    try {
      const g = engrave(host, {
        notes: shown,
        keyFifths,
        timeSig,
        clef,
        width,
        colorOf: (i) => (i === playingIndex ? PLAY_COLOR : i === highlighted || (i >= lo && i <= hi) ? SELECT_COLOR : null),
      })
      setGeo(g)
    } catch (e) {
      console.warn('staff engraving failed', e)
    }
  }, [shown, highlighted, lo, hi, playingIndex, keyFifths, timeSig, clef, width, fontReady])

  const yOf = (system: number, d: number) => {
    const s = geo!.systems[system]
    return s.top + (topLineDiatonic(s.clef) - d) * HALF
  }

  /** Pointer position in VexFlow units. */
  const local = (e: ReactPointerEvent) => {
    const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect()
    const k = geo?.scale ?? SCALE
    return { x: (e.clientX - r.left) / k, y: (e.clientY - r.top) / k }
  }

  const systemAt = (y: number) => {
    if (!geo) return 0
    const i = Math.floor(y / SYSTEM_H)
    return Math.max(0, Math.min(geo.systems.length - 1, i))
  }

  const diatonicAt = (system: number, y: number) => {
    const s = geo!.systems[system]
    const top = topLineDiatonic(s.clef)
    const d = top - Math.round((y - s.top) / HALF)
    return Math.max(top - 8 - LEDGER_REACH * 2, Math.min(top + LEDGER_REACH * 2, d))
  }

  const hitNote = (x: number, y: number): number | null => {
    if (!geo) return null
    for (const g of geo.pieces) {
      if (x >= g.x - 3 && x <= g.x + g.w + 3 && y >= g.y - 3 && y <= g.y + g.h + 3) return g.noteIndex
    }
    return null
  }

  const firstPiece = (noteIndex: number) => geo?.pieces.find((g) => g.noteIndex === noteIndex)

  const caret = useMemo(() => {
    if (!geo) return null
    if (p.cursor < p.notes.length) {
      const g = geo.pieces.find((q) => q.noteIndex === p.cursor)
      if (g) return { system: g.system, x: g.left - 7 }
    }
    return geo.end
  }, [geo, p.cursor, p.notes.length])

  const onPointerMove = (e: ReactPointerEvent<SVGSVGElement>) => {
    if (!geo) return
    const { x, y } = local(e)
    const drag = dragRef.current
    if (drag && drag.pointerId === e.pointerId) {
      const g = firstPiece(drag.index)
      const sys = g ? g.system : systemAt(y)
      const delta = diatonicAt(sys, y) - drag.startD
      const midi = delta === 0 ? drag.startMidi : clampMidi(diatonicToMidi(drag.noteD + delta, p.keyFifths))
      if (midi !== drag.midi) {
        drag.midi = midi
        setDragShow({ index: drag.index, midi })
        p.onPreview(midi)
      }
      return
    }
    if (hitNote(x, y) !== null) {
      setHover(null)
      return
    }
    const system = caret ? caret.system : systemAt(y)
    const d = diatonicAt(system, y)
    setHover((h) => (h && h.system === system && h.d === d ? h : { system, d }))
  }

  const onPointerDown = (e: ReactPointerEvent<SVGSVGElement>) => {
    if (!geo || e.button !== 0) return
    e.preventDefault()
    ;(e.currentTarget.closest('.staff-editor') as HTMLElement | null)?.focus({ preventScroll: true })
    const { x, y } = local(e)
    const hit = hitNote(x, y)
    if (hit !== null) {
      p.onSelect(hit, e.shiftKey)
      if (e.shiftKey) return
      const midi = p.notes[hit]?.midi
      const g = firstPiece(hit)
      if (midi != null && g) {
        dragRef.current = {
          index: hit,
          pointerId: e.pointerId,
          startMidi: midi,
          noteD: diatonicIndex(spell(midi, p.keyFifths)),
          startD: diatonicAt(g.system, y),
          midi,
        }
        e.currentTarget.setPointerCapture(e.pointerId)
      }
      return
    }
    // Empty staff: add a note at that pitch right after the selected note.
    const system = caret ? caret.system : systemAt(y)
    const insertMidi = clampMidi(diatonicToMidi(diatonicAt(system, y), p.keyFifths))
    if (e.pointerType === 'touch' || e.pointerType === 'pen') {
      pendingInsertRef.current = { pointerId: e.pointerId, midi: insertMidi }
      return
    }
    p.onInsert(insertMidi)
  }

  const endDrag = (e: ReactPointerEvent<SVGSVGElement>) => {
    const pending = pendingInsertRef.current
    if (pending && pending.pointerId === e.pointerId) {
      pendingInsertRef.current = null
      // A cancelled touch (e.g. the browser took it over for scrolling) adds nothing.
      if (e.type === 'pointerup') p.onInsert(pending.midi)
      return
    }
    const drag = dragRef.current
    if (!drag || drag.pointerId !== e.pointerId) return
    dragRef.current = null
    if (drag.midi !== drag.startMidi) p.onSetPitch(drag.index, drag.midi)
    setDragShow(null)
  }

  const ghost = hover && geo && caret && dragShow === null ? hover : null
  const ghostMidi = ghost ? clampMidi(diatonicToMidi(ghost.d, p.keyFifths)) : null

  return (
    <div
      ref={wrapRef}
      className="staff-editor input-mode"
      role="group"
      tabIndex={0}
      aria-label="Melody staff editor"
    >
      <div ref={hostRef} className="staff-vex" aria-hidden="true" />
      {geo && (
        <svg
          className="staff-overlay"
          width={geo.width * geo.scale}
          height={geo.height * geo.scale}
          viewBox={`0 0 ${geo.width} ${geo.height}`}
          onPointerMove={onPointerMove}
          onPointerDown={onPointerDown}
          onPointerUp={endDrag}
          onPointerCancel={endDrag}
          onPointerLeave={() => setHover(null)}
          style={{ cursor: 'crosshair' }}
        >
          {geo.pieces.map((g, i) => (
            <rect key={i} className="staff-hit" x={g.x - 3} y={g.y - 3} width={g.w + 6} height={g.h + 6} />
          ))}
          {geo && hi > lo &&
            geo.systems.map((sys, si) => {
              const ps = geo.pieces.filter((g) => g.system === si && g.noteIndex >= lo && g.noteIndex <= hi)
              if (ps.length === 0) return null
              const x0 = Math.min(...ps.map((g) => g.x)) - 6
              const x1 = Math.max(...ps.map((g) => g.x + g.w)) + 6
              return (
                <rect key={`range-${si}`} className="staff-range" x={x0} y={sys.top - SPACE} width={x1 - x0} height={SPACE * 6} rx={3} />
              )
            })}
          {caret && hi <= lo && (
            <rect
              className="staff-caret"
              x={caret.x - 1.5}
              y={geo.systems[caret.system].top - SPACE * 1.5}
              width={3}
              height={SPACE * 7}
              rx={1.5}
            />
          )}
          {ghost && caret && ghostMidi !== null && (
            <GhostNote
              x={caret.x + 5}
              y={yOf(ghost.system, ghost.d)}
              d={ghost.d}
              top={topLineDiatonic(geo.systems[ghost.system].clef)}
              staffTop={geo.systems[ghost.system].top}
              value={p.value}
              label={spelledName(spell(ghostMidi, p.keyFifths))}
            />
          )}
        </svg>
      )}
      {!fontReady && <div className="staff-loading muted small">Loading notation font…</div>}
    </div>
  )
}

const HEAD_GLYPH: Record<DurationName, string> = {
  whole: '\uE0A2',
  half: '\uE0A3',
  quarter: '\uE0A4',
  eighth: '\uE0A4',
  sixteenth: '\uE0A4',
  thirtySecond: '\uE0A4',
  sixtyFourth: '\uE0A4',
}

function GhostNote(props: { x: number; y: number; d: number; top: number; staffTop: number; value: DurationName; label: string }) {
  const { x, y, d, top, staffTop, value, label } = props
  const headW = value === 'whole' ? 16.5 : 11.8
  const ledgers: number[] = []
  for (let l = top + 2; l <= d; l += 2) ledgers.push(l)
  for (let l = top - 10; l >= d; l -= 2) ledgers.push(l)
  const yOfD = (dd: number) => staffTop + (top - dd) * HALF
  const stemUp = d < top - 4
  return (
    <g className="staff-ghost" pointerEvents="none">
      {ledgers.map((l) => (
        <line key={l} x1={x - 4} x2={x + headW + 4} y1={yOfD(l)} y2={yOfD(l)} strokeWidth={1.3} />
      ))}
      <text x={x} y={y} fontFamily="Bravura" fontSize={40}>
        {HEAD_GLYPH[value]}
      </text>
      {value !== 'whole' &&
        (stemUp ? (
          <line x1={x + headW - 0.6} x2={x + headW - 0.6} y1={y - 1} y2={y - 35} strokeWidth={1.2} />
        ) : (
          <line x1={x + 0.6} x2={x + 0.6} y1={y + 1} y2={y + 35} strokeWidth={1.2} />
        ))}
      <text className="staff-ghost-label" x={x + headW + 6} y={y - 6} fontSize={9}>
        {label}
      </text>
    </g>
  )
}
