import type { MouseEvent } from 'react'
import type { TimeSig } from '../../api/types'
import { DURATION_KEY, DURATION_LABEL, type DurationName } from '../../lib/music'
import { KEY_OPTIONS, type AccidentalKind } from '../../lib/pitch'
import type { ClefSetting } from '../../state/queryReducer'

/** SMuFL code points (rendered with the Bravura font VexFlow loads). */
const NOTE_GLYPH: Record<DurationName, string> = {
  sixtyFourth: '\uE1DD',
  thirtySecond: '\uE1DB',
  sixteenth: '\uE1D9',
  eighth: '\uE1D7',
  quarter: '\uE1D5',
  half: '\uE1D3',
  whole: '\uE1D2',
}
const DOT_GLYPH = '\uE1E7'
const REST_GLYPH = '\uE4E5'
/** Plain Unicode accidentals: VexFlow's bundled Bravura subset lacks the standalone SMuFL ones. */
const ACC_GLYPH: Record<AccidentalKind, string> = { sharp: '\u266F', natural: '\u266E', flat: '\u266D' }
const ACC_KEY: Record<AccidentalKind, string> = { sharp: '+', natural: '=', flat: '-' }

const TOOLBAR_DURATIONS: DurationName[] = ['sixtyFourth', 'thirtySecond', 'sixteenth', 'eighth', 'quarter', 'half', 'whole']

const TIME_SIGNATURES: TimeSig[] = [
  { beats: 4, beatType: 4 },
  { beats: 3, beatType: 4 },
  { beats: 2, beatType: 4 },
  { beats: 2, beatType: 2 },
  { beats: 6, beatType: 8 },
  { beats: 3, beatType: 8 },
  { beats: 9, beatType: 8 },
  { beats: 12, beatType: 8 },
  { beats: 5, beatType: 4 },
]

interface Props {
  value: DurationName
  dotted: boolean
  tripletActive: boolean
  tripletAllowed: boolean
  dotDisabled: boolean
  /** Several notes selected: note values, dot and triplet don't apply. */
  rhythmLocked: boolean
  onTriplet: () => void
  editingSelected: boolean
  /** How many notes the remove button would act on (0 disables it). */
  selectedCount: number
  onRemove: () => void
  canUndo: boolean
  canRedo: boolean
  keyFifths: number
  timeSig: TimeSig
  clef: ClefSetting
  onValue: (v: DurationName) => void
  onToggleDot: () => void
  onRest: () => void
  onAccidental: (k: AccidentalKind) => void
  onUndo: () => void
  onRedo: () => void
  onKey: (fifths: number) => void
  onTimeSig: (t: TimeSig) => void
  onClef: (c: ClefSetting) => void
}

/**
 * A SMuFL glyph drawn in a fixed SVG box. Bravura's font metrics are huge, so CSS line boxes put
 * glyphs at unpredictable heights; an explicit SVG baseline keeps every button aligned.
 * `baseline` is in box units (0 = top, 32 = bottom).
 */
function Glyph({ char, baseline, size = 22 }: { char: string; baseline: number; size?: number }) {
  return (
    <svg className="nit-glyph" viewBox="0 0 20 32" width="20" height="32" aria-hidden="true">
      <text x="10" y={baseline} textAnchor="middle" fontFamily="Bravura" fontSize={size}>
        {char}
      </text>
    </svg>
  )
}

/** Buttons must not steal focus, so keyboard shortcuts keep working after a click. */
const keepFocus = (e: MouseEvent) => e.preventDefault()

export function NoteInputToolbar(p: Props) {
  return (
    <div className="nit" role="toolbar" aria-label="Note input">
      <div className="nit-group" role="radiogroup" aria-label="Note value">
        {TOOLBAR_DURATIONS.map((d) => (
          <button
            key={d}
            type="button"
            role="radio"
            aria-checked={p.value === d}
            aria-label={`${DURATION_LABEL[d]} note`}
            className={`nit-btn ${p.value === d ? 'on' : ''}`}
            disabled={p.rhythmLocked}
            title={`${DURATION_LABEL[d]} note (${DURATION_KEY[d]}) — changes the selected note`}
            onMouseDown={keepFocus}
            onClick={() => p.onValue(d)}
          >
            <Glyph char={NOTE_GLYPH[d]} baseline={25} />
            <kbd aria-hidden="true">{DURATION_KEY[d]}</kbd>
          </button>
        ))}
        <button
          type="button"
          className={`nit-btn ${p.dotted ? 'on' : ''}`}
          aria-pressed={p.dotted}
          aria-label="Dotted"
          disabled={p.dotDisabled || p.rhythmLocked}
          title="Augmentation dot (.)"
          onMouseDown={keepFocus}
          onClick={p.onToggleDot}
        >
          <Glyph char={DOT_GLYPH} baseline={22} size={26} />
          <kbd aria-hidden="true">.</kbd>
        </button>
        <button type="button" className={`nit-btn ${p.tripletActive ? 'on' : ''}`}
          aria-label="Triplet" aria-pressed={p.tripletActive}
          disabled={!p.tripletActive && !p.tripletAllowed}
          title="Triplet (T): turns the selected note into 3 notes lasting as long — quarter → triplet eighths, half → triplet quarters. Delete a triplet's rest to remove the triplet."
          onMouseDown={keepFocus} onClick={p.onTriplet}>
          <span className="nit-tuplet" aria-hidden="true">3</span>
          <kbd aria-hidden="true">T</kbd>
        </button>
      </div>
      <div className="nit-group">
        <button type="button" className="nit-btn" aria-label="Rest" title={p.editingSelected ? 'Add a rest after the selected note (0)' : 'Add a rest (0)'} onMouseDown={keepFocus} onClick={p.onRest}>
          <Glyph char={REST_GLYPH} baseline={17} />
          <kbd aria-hidden="true">0</kbd>
        </button>
      </div>
      <div className="nit-group">
        {(['sharp', 'natural', 'flat'] as const).map((k) => (
          <button
            key={k}
            type="button"
            className="nit-btn"
            aria-label={k}
            title={`${k[0].toUpperCase()}${k.slice(1)} on the selected note (${ACC_KEY[k]})`}
            onMouseDown={keepFocus}
            onClick={() => p.onAccidental(k)}
          >
            <span className="nit-acc" aria-hidden="true">{ACC_GLYPH[k]}</span>
            <kbd aria-hidden="true">{ACC_KEY[k]}</kbd>
          </button>
        ))}
      </div>
      <div className="nit-group">
        <button
          type="button"
          className="nit-btn nit-remove"
          title="Remove the selected note (Backspace)"
          onMouseDown={keepFocus}
          onClick={p.onRemove}
          disabled={p.selectedCount === 0}
        >
          <svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true">
            <path d="M7 4h10a1 1 0 011 1v10a1 1 0 01-1 1H7l-5-6zM9.5 7.5l5 5M14.5 7.5l-5 5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          {p.selectedCount > 1 ? 'Remove notes' : 'Remove note'}
        </button>
      </div>
      <div className="nit-group">
        <button type="button" className="nit-btn" aria-label="Undo" title="Undo (Ctrl+Z)" onMouseDown={keepFocus} onClick={p.onUndo} disabled={!p.canUndo}>
          <svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true">
            <path d="M7 5L3 9l4 4M3.5 9H12a5 5 0 010 10h-2" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
        <button type="button" className="nit-btn" aria-label="Redo" title="Redo (Ctrl+Y / Ctrl+Shift+Z)" onMouseDown={keepFocus} onClick={p.onRedo} disabled={!p.canRedo}>
          <svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true">
            <path d="M13 5l4 4-4 4M16.5 9H8a5 5 0 000 10h2" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
      </div>
      <div className="nit-group nit-selects">
        <label title="Key signature (changes how notes are spelled and which pitch A–G enter; not a search filter)">
          <span className="sr-only">Key signature</span>
          <select value={p.keyFifths} onChange={(e) => {
              p.onKey(Number(e.target.value))
              e.target.blur()
            }}>
            {KEY_OPTIONS.map((k) => (
              <option key={k.fifths} value={k.fifths}>
                {k.label}
              </option>
            ))}
          </select>
        </label>
        <label title="Time signature (bar lines only)">
          <span className="sr-only">Time signature</span>
          <select
            value={`${p.timeSig.beats}/${p.timeSig.beatType}`}
            onChange={(e) => {
              const [beats, beatType] = e.target.value.split('/').map(Number)
              p.onTimeSig({ beats, beatType })
              e.target.blur()
            }}
          >
            {TIME_SIGNATURES.map((t) => (
              <option key={`${t.beats}/${t.beatType}`} value={`${t.beats}/${t.beatType}`}>
                {t.beats}/{t.beatType}
              </option>
            ))}
          </select>
        </label>
        <label title="Clef">
          <span className="sr-only">Clef</span>
          <select value={p.clef} onChange={(e) => {
              p.onClef(e.target.value as ClefSetting)
              e.target.blur()
            }}>
            <option value="auto">Auto clef</option>
            <option value="treble">Treble</option>
            <option value="bass">Bass</option>
          </select>
        </label>
      </div>
    </div>
  )
}
