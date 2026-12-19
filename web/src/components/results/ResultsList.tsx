import type { SearchResponse } from '../../api/types'
import type { Playback } from '../../hooks/usePlayback'
import { ResultCard } from './ResultCard'

export type SearchState =
  | { status: 'idle' }
  | { status: 'loading'; previous: SearchResponse | null }
  | { status: 'done'; response: SearchResponse }
  | { status: 'error'; message: string; code: string }

interface Props {
  state: SearchState
  playback: Playback
  onRetry: () => void
  hasFilters: boolean
}

export function ResultsList({ state, playback, onRetry, hasFilters }: Props) {
  if (state.status === 'idle') {
    return (
      <div className="empty-state">
        <div className="empty-icon" aria-hidden="true">
          ♫
        </div>
        <h2>Search sheet music by melody</h2>
        <p className="muted">
          Enter at least four notes — pitches and rhythm — then press <kbd>Enter</kbd>. Rests are fine, chords aren’t.
          Results show where the melody appears, rendered as sheet music.
        </p>
      </div>
    )
  }
  if (state.status === 'error') {
    return (
      <div className="empty-state error-state" role="alert">
        <h2>Search failed</h2>
        <p>{state.message}</p>
        {state.code === 'network' && (
          <p className="muted small">
            Start the server (<code>cargo run --bin musisearch-server</code> in <code>engine/</code>) or run the UI with{' '}
            <code>npm run dev:mock</code>.
          </p>
        )}
        <button type="button" className="btn" onClick={onRetry}>
          Try again
        </button>
      </div>
    )
  }
  const response = state.status === 'done' ? state.response : state.previous
  const loading = state.status === 'loading'

  if (!response) {
    return (
      <div className="results" aria-busy="true">
        {[0, 1, 2].map((i) => (
          <div key={i} className="card result skeleton-card">
            <div className="skeleton line" />
            <div className="skeleton line short" />
            <div className="skeleton" />
          </div>
        ))}
      </div>
    )
  }

  return (
    <div className={`results ${loading ? 'stale' : ''}`} aria-busy={loading}>
      <div className="results-meta">
        <span>
          <strong>{response.results.length}</strong> {response.results.length === 1 ? 'match' : 'matches'}
        </span>
        <span className="muted small">
          {response.mode === 'exact' ? 'exact key' : 'any key'} · {response.queryNoteCount} notes ·{' '}
          {response.candidatesConsidered.toLocaleString()} candidates · {response.tookMs.toFixed(1)} ms
        </span>
        {loading && <span className="pill">Updating…</span>}
      </div>
      {response.results.length === 0 ? (
        <div className="empty-state">
          <h2>No matches</h2>
          <p className="muted">
            {response.mode === 'exact'
              ? 'Try “Any key” — the piece may be in a different key than you entered.'
              : 'Check the notes and rhythm, or try a longer or shorter fragment.'}
            {hasFilters && ' Filters are active — clearing them may help.'}
          </p>
        </div>
      ) : (
        response.results.map((r) => (
          <ResultCard
            key={`${r.rank}-${r.song.id}-${r.line.lineId}-${r.span.startMeasure}`}
            result={r}
            mode={response.mode}
            queryNoteCount={response.queryNoteCount}
            playback={playback}
          />
        ))
      )}
    </div>
  )
}
