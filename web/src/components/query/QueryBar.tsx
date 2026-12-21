import type { Mode } from '../../api/types'
import { MIN_QUERY_NOTES } from '../../state/queryReducer'

interface Props {
  mode: Mode
  onMode: (m: Mode) => void
  pitchedCount: number
  noteCount: number
  playing: boolean
  searching: boolean
  onPlay: () => void
  onSearch: () => void
  onClear: () => void
}

const MODE_HELP: Record<Mode, string> = {
  exact: 'Same pitches as entered, in any octave.',
  any: 'Same melody starting on any note; transposition shown.',
}

export function QueryBar(p: Props) {
  const tooShort = p.pitchedCount < MIN_QUERY_NOTES
  return (
    <div className="query-bar">
      <div className="mode-row">
        <div className="seg" role="radiogroup" aria-label="Match mode">
          {(['exact', 'any'] as const).map((m) => (
            <button
              key={m}
              type="button"
              role="radio"
              aria-checked={p.mode === m}
              className={`seg-btn wide ${p.mode === m ? 'on' : ''}`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => p.onMode(m)}
            >
              {m === 'exact' ? 'Exact match' : 'Relative match'}
            </button>
          ))}
        </div>
        <span className="muted small">{MODE_HELP[p.mode]}</span>
      </div>
      <div className="action-row">
        <button
          type="button"
          className="btn"
          onMouseDown={(e) => e.preventDefault()}
          onClick={p.onClear}
          disabled={p.noteCount === 0}
          title="Remove all notes"
        >
          Clear
        </button>
        <span className="spacer" />
        <button
          type="button"
          className="btn"
          onMouseDown={(e) => e.preventDefault()}
          onClick={p.onPlay}
          disabled={p.pitchedCount === 0}
          title="Play the query (Space)"
        >
          {p.playing ? 'Stop' : 'Play'}
        </button>
        <button
          type="button"
          className="btn primary"
          onMouseDown={(e) => e.preventDefault()}
          onClick={p.onSearch}
          disabled={tooShort || p.searching}
          title="Search (Enter)"
        >
          {p.searching ? 'Searching…' : 'Search'}
        </button>
      </div>
      {tooShort && p.noteCount > 0 && (
        <p className="warn" role="status">
          At least {MIN_QUERY_NOTES} pitched notes required ({p.pitchedCount} so far).
        </p>
      )}
    </div>
  )
}