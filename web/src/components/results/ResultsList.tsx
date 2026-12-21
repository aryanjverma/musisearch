import { API_IS_LOCAL } from '../../api/client'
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
        <p>Enter at least 4 notes and press Search.</p>
      </div>
    )
  }
  if (state.status === 'error') {
    return (
      <div className="empty-state error-state" role="alert">
        <h2>Search failed</h2>
        <p>{state.message}</p>
        {state.code === 'network' && API_IS_LOCAL && (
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
          <div key={i} className="result skeleton-card">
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
          {response.results.length} {response.results.length === 1 ? 'match' : 'matches'}
        </span>
        <span className="muted">
          {response.mode === 'exact' ? 'exact match' : 'relative match'} · {response.queryNoteCount} notes ·{' '}
          {response.candidatesConsidered.toLocaleString()} candidates · {response.tookMs.toFixed(1)} ms
        </span>
        {loading && <span className="muted">Updating…</span>}
      </div>
      {response.results.length === 0 ? (
        <div className="empty-state" style={{ border: 0, borderRadius: 0 }}>
          <p>
            {response.mode === 'exact'
              ? 'No matches at these exact pitches. Try Relative match.'
              : 'No matches. Check notes and rhythm.'}
            {hasFilters && ' Active filters may be limiting results.'}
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