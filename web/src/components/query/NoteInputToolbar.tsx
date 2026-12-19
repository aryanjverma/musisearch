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
const ACC_GLYPH: Record<AccidentalKind, string> = { sharp: '\uE262', natural: '\uE261', flat: '\uE260' }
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
  inputMode: boolean
  value: DurationName
  dotted: boolean
  editingSelected: boolean
  canUndo: boolean
  canRedo: boolean
  keyFifths: number
  timeSig: TimeSig
  clef: ClefSetting
  onToggleInput: () => void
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

/** Buttons must not steal focus, so keyboard shortcuts keep working after a click. */
const keepFocus = (e: MouseEvent) => e.preventDefault()

export function NoteInputToolbar(p: Props) {
  return (
    <div className="nit" role="toolbar" aria-label="Note input">
      <div className="nit-group">
        <button
          type="button"
          className={`nit-btn nit-mode ${p.inputMode ? 'on' : ''}`}
          aria-pressed={p.inputMode}
          title="Note-input mode (N) — click the staff or type A–G to add notes; Esc to leave"
          onMouseDown={keepFocus}
          onClick={p.onToggleInput}
        >
          <svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true">
            <path d="M3 17l1-4L13.5 3.5l3 3L7 16z M12 5l3 3" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" />
          </svg>
          <span>N</span>
        </button>
      </div>
      <div className="nit-group" role="radiogroup" aria-label="Note value">
        {TOOLBAR_DURATIONS.map((d) => (
          <button
            key={d}
            type="button"
            role="radio"
            aria-checked={p.value === d}
            aria-label={`${DURATION_LABEL[d]} note`}
            className={`nit-btn ${p.value === d ? 'on' : ''}`}
            title={`${DURATION_LABEL[d]} note (${DURATION_KEY[d]})`}
            onMouseDown={keepFocus}
            onClick={() => p.onValue(d)}
          >
            <span className="smufl note">{NOTE_GLYPH[d]}</span>
            <kbd>{DURATION_KEY[d]}</kbd>
          </button>
        ))}
        <button
          type="button"
          className={`nit-btn ${p.dotted ? 'on' : ''}`}
          aria-pressed={p.dotted}
          aria-label="Dotted"
          title="Augmentation dot (.)"
          onMouseDown={keepFocus}
          onClick={p.onToggleDot}
        >
          <span className="smufl dot">{DOT_GLYPH}</span>
          <kbd>.</kbd>
        </button>
      </div>
      <div className="nit-group">
        <button type="button" className="nit-btn" aria-label="Rest" title={p.editingSelected ? 'Turn the selected note into a rest (0)' : 'Enter a rest (0)'} onMouseDown={keepFocus} onClick={p.onRest}>
          <span className="smufl rest">{REST_GLYPH}</span>
          <kbd>0</kbd>
        </button>
      </div>
      <div className="nit-group">
        {(['sharp', 'natural', 'flat'] as const).map((k) => (
          <button
            key={k}
            type="button"
            className="nit-btn"
            aria-label={k}
            title={`${k[0].toUpperCase()}${k.slice(1)} on the selected / last note (${ACC_KEY[k]})`}
            onMouseDown={keepFocus}
            onClick={() => p.onAccidental(k)}
          >
            <span className="smufl acc">{ACC_GLYPH[k]}</span>
            <kbd>{ACC_KEY[k]}</kbd>
          </button>
        ))}
      </div>
      <div className="nit-group">
        <button type="button" className="nit-btn" aria-label="Undo" title="Undo (Ctrl+Z)" onMouseDown={keepFocus} onClick={p.onUndo} disabled={!p.canUndo}>
          ↶
        </button>
        <button type="button" className="nit-btn" aria-label="Redo" title="Redo (Ctrl+Y / Ctrl+Shift+Z)" onMouseDown={keepFocus} onClick={p.onRedo} disabled={!p.canRedo}>
          ↷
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
