import { Fragment, useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react'
import { ApiError, errorMessage, getFacets, getHealth, MOCK_MODE, search } from './api/client'
import type { FacetsResponse, Filters, HealthResponse, Mode, QueryNote } from './api/types'
import { FiltersPanel } from './components/query/FiltersPanel'
import { activeFilterCount, cleanFilters } from './lib/filters'
import { HumRecorder } from './components/query/HumRecorder'
import { NoteInputToolbar } from './components/query/NoteInputToolbar'
import { PianoKeyboard } from './components/query/PianoKeyboard'
import { QueryBar } from './components/query/QueryBar'
import { StaffEditor } from './components/query/StaffEditor'
import { ResultsList, type SearchState } from './components/results/ResultsList'
import { useHumming } from './hooks/useHumming'
import { sequenceToEvents, usePlayback } from './hooks/usePlayback'
import { EXAMPLES } from './lib/examples'
import type { TranscribedNote } from './lib/humming'
import { isTypingTarget, mapKey, SHORTCUTS, type KeyCommand } from './lib/keymap'
import { DURATION_LABEL, durationQuarters } from './lib/music'
import { spell, spelledName } from './lib/pitch'
import {
  canRedo,
  canUndo,
  canMakeTriplet,
  selectionRange,
  editTarget,
  initialQueryState,
  MAX_QUERY_NOTES,
  MIN_QUERY_NOTES,
  pitchedCount,
  queryReducer,
  toQueryNotes,
} from './state/queryReducer'

const QUERY_PLAY_ID = 'query'

type Health = { status: 'checking' } | { status: 'ok'; data: HealthResponse } | { status: 'down'; message: string }

/** `active` is false while another page (a song's score) is shown: global shortcuts are off then. */
export default function App({ active = true }: { active?: boolean }) {
  const [q, dispatch] = useReducer(queryReducer, initialQueryState)
  const [mode, setMode] = useState<Mode>('exact')
  const [filters, setFilters] = useState<Filters>({})
  const [facets, setFacets] = useState<FacetsResponse | null>(null)
  const [facetsError, setFacetsError] = useState<string | null>(null)
  const [health, setHealth] = useState<Health>({ status: 'checking' })
  const [searchState, setSearchState] = useState<SearchState>({ status: 'idle' })
  /** seq of the last entered pitch whose key flash has finished */
  const [flashDone, setFlashDone] = useState(0)
  const [pianoOpen, setPianoOpen] = useState(true)
  const playback = usePlayback()
  /** Skip the next `q.sound` effect preview when we already previewed inside the same tap. */
  const skipNextSoundPreview = useRef(false)
  const abortRef = useRef<AbortController | null>(null)
  const resultsRef = useRef<HTMLElement | null>(null)

  const queryNotes = useMemo(() => toQueryNotes(q.notes), [q.notes])
  const pitched = pitchedCount(q.notes)

  // Facets load once the server is reachable (retried if it comes up later).
  const healthOk = health.status === 'ok'
  const healthDownMsg = health.status === 'down' ? health.message : null
  useEffect(() => {
    if (!healthOk || facets) return
    let cancelled = false
    getFacets()
      .then((f) => {
        if (cancelled) return
        setFacets(f)
        setFacetsError(null)
      })
      .catch((e) => !cancelled && setFacetsError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [healthOk, healthDownMsg, facets])

  const runSearch = useCallback(
    async (m: Mode = mode, f: Filters = filters, notes: QueryNote[] = queryNotes) => {
      if (pitchedCount(notes) < MIN_QUERY_NOTES) return
      abortRef.current?.abort()
      const ctrl = new AbortController()
      abortRef.current = ctrl
      setSearchState((s) => ({
        status: 'loading',
        previous: s.status === 'done' ? s.response : s.status === 'loading' ? s.previous : null,
      }))
      try {
        const response = await search({ notes, mode: m, filters: cleanFilters(f), limit: 20 }, ctrl.signal)
        if (ctrl.signal.aborted) return
        setSearchState({ status: 'done', response })
        // A successful search means the server is up, even if the health check failed earlier.
        setHealth((h) => (h.status === 'down' ? { status: 'checking' } : h))
      } catch (e) {
        if (ctrl.signal.aborted || (e as Error).name === 'AbortError') return
        setSearchState({ status: 'error', message: errorMessage(e), code: e instanceof ApiError ? e.code : 'unknown' })
      }
    },
    [mode, filters, queryNotes],
  )

  // Health check on start, and again after a successful search while the server looked offline.
  useEffect(() => {
    if (health.status !== 'checking') return
    let cancelled = false
    getHealth()
      .then((data) => !cancelled && setHealth({ status: 'ok', data }))
      .catch((e) => !cancelled && setHealth({ status: 'down', message: errorMessage(e) }))
    return () => {
      cancelled = true
    }
  }, [health.status])

  const hasSearched = searchState.status === 'done' || searchState.status === 'loading'

  // The editor sits above the results: when a search finishes, bring the results into view if
  // they start below the fold (runs after the results have rendered).
  const doneResponse = searchState.status === 'done' ? searchState.response : null
  useEffect(() => {
    const el = resultsRef.current
    if (doneResponse && el && el.getBoundingClientRect().top > window.innerHeight - 120)
      el.scrollIntoView({ behavior: 'smooth', block: 'start' })
  }, [doneResponse])

  const changeMode = (m: Mode) => {
    setMode(m)
    if (hasSearched) void runSearch(m, filters)
  }

  // Filters re-run an existing search, debounced (tempo inputs change per keystroke).
  const filterTimer = useRef<number | undefined>(undefined)
  const changeFilters = (f: Filters) => {
    setFilters(f)
    if (!hasSearched) return
    clearTimeout(filterTimer.current)
    filterTimer.current = window.setTimeout(() => void runSearch(mode, f), 350)
  }

  const togglePlayQuery = useCallback(() => {
    if (playback.playingId === QUERY_PLAY_ID) playback.stop()
    else void playback.play(QUERY_PLAY_ID, sequenceToEvents(queryNotes))
  }, [playback, queryNotes])

  // A hum becomes the query and is searched right away. People rarely hum in the original key: relative match.
  const humming = useHumming((transcribed: TranscribedNote[]) => {
    const notes = transcribed.slice(0, MAX_QUERY_NOTES)
    dispatch({ type: 'load', notes })
    setMode('any')
    const query = notes.map((n) => ({ midi: n.midi, duration: durationQuarters(n.value, n.dotted) }))
    void runSearch('any', filters, query)
  })
  const { cancel: cancelHumming } = humming
  useEffect(() => {
    if (!active) cancelHumming()
  }, [active, cancelHumming])
  const startHumming = () => {
    playback.stop()
    void humming.start()
  }

  // Audible + visual feedback whenever a pitch is entered or changed (letters, clicks, arrows, piano, drag).
  const { previewNote } = playback
  const durRef = useRef(durationQuarters(q.value, q.dotted))
  useEffect(() => {
    durRef.current = durationQuarters(q.value, q.dotted)
  }, [q.value, q.dotted])
  useEffect(() => {
    const sound = q.sound
    if (!sound) return
    // Piano and staff taps preview inside the tap itself (mobile audio activation); don't play it twice.
    if (skipNextSoundPreview.current) skipNextSoundPreview.current = false
    else void previewNote(sound.midi, Math.min(1, durRef.current))
    const t = window.setTimeout(() => setFlashDone(sound.seq), 220)
    return () => clearTimeout(t)
  }, [q.sound, previewNote])
  const flash = q.sound && q.sound.seq !== flashDone ? q.sound.midi : null

  const runCommand = useCallback(
    (cmd: KeyCommand) => {
      if (humming.state.status !== 'idle') {
        // While recording, keys only end it: note previews and playback would be recorded too.
        if (cmd.type === 'escape') humming.cancel()
        else if (cmd.type === 'search' || cmd.type === 'play') humming.finish()
        return
      }
      switch (cmd.type) {
        case 'escape':
          return dispatch({ type: 'escape' })
        case 'letter':
          return dispatch({ type: 'letter', letter: cmd.letter })
        case 'duration':
          return dispatch({ type: 'setDuration', value: cmd.name })
        case 'dot':
          return dispatch({ type: 'toggleDot' })
        case 'triplet':
          return dispatch({ type: 'makeTriplet' })
        case 'rest':
          return dispatch({ type: 'addRest' })
        case 'transpose':
          return dispatch({ type: 'transpose', semitones: cmd.semitones })
        case 'accidental':
          return dispatch({ type: 'accidental', kind: cmd.kind })
        case 'left':
          return dispatch({ type: 'moveLeft', extend: cmd.extend })
        case 'right':
          return dispatch({ type: 'moveRight', extend: cmd.extend })
        case 'home':
          return dispatch({ type: 'moveTo', to: 'start', extend: cmd.extend })
        case 'end':
          return dispatch({ type: 'moveTo', to: 'end', extend: cmd.extend })
        case 'selectAll':
          return dispatch({ type: 'selectAll' })
        case 'backspace':
          return dispatch({ type: 'backspace' })
        case 'delete':
          return dispatch({ type: 'delete' })
        case 'undo':
          return dispatch({ type: 'undo' })
        case 'redo':
          return dispatch({ type: 'redo' })
        case 'play':
          return togglePlayQuery()
        case 'search':
          return void runSearch()
      }
    },
    [togglePlayQuery, runSearch, humming],
  )

  // Global keyboard shortcuts (registered once; always calls the latest runCommand).
  const commandRef = useRef(runCommand)
  const activeRef = useRef(active)
  useEffect(() => {
    commandRef.current = runCommand
    activeRef.current = active
  }, [runCommand, active])
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!activeRef.current || e.defaultPrevented || isTypingTarget(e.target)) return
      const cmd = mapKey(e)
      if (!cmd) return
      const el = e.target as HTMLElement | null
      // Let Space/Enter activate a button the user tabbed to; buttons focused by a mouse click don't keep them.
      if (
        (cmd.type === 'play' || cmd.type === 'search') &&
        el?.matches?.('button, a, summary, [role="button"]') &&
        el.matches(':focus-visible')
      )
        return
      e.preventDefault()
      commandRef.current(cmd)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const keyboardActive = useMemo(() => {
    const a: number[] = []
    if (flash !== null) a.push(flash)
    const t = editTarget(q)
    const sel = t !== null ? q.notes[t] : null
    if (sel?.midi != null) a.push(sel.midi)
    if (playback.playingId === QUERY_PLAY_ID && playback.activeIndex !== null) {
      const m = q.notes[playback.activeIndex]?.midi
      if (m != null) a.push(m)
    }
    return a
  }, [flash, q, playback.playingId, playback.activeIndex])

  const targetIndex = editTarget(q)
  const range = selectionRange(q)
  const targetNote = targetIndex !== null ? q.notes[targetIndex] : null
  const targetSummary =
    targetIndex !== null && targetNote
      ? `Note ${targetIndex + 1} (${targetNote.midi === null ? 'rest' : spelledName(spell(targetNote.midi, q.keyFifths))}, ${targetNote.triplet !== undefined ? 'triplet ' : ''}${targetNote.dotted ? 'dotted ' : ''}${DURATION_LABEL[targetNote.value].toLowerCase()})`
      : null
  const filterCount = activeFilterCount(filters)

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-name">musisearch</span>
        </div>
        <div className="topbar-end">
          <HealthStatus health={health} />
          <a className="repo-link" href={REPO_URL} target="_blank" rel="noopener noreferrer" title="Source code on GitHub">
            <GitHubMark />
            <span>GitHub</span>
          </a>
        </div>
      </header>

      <main className="layout">
        <div className="intro">
          <h1>Find sheet music by melody</h1>
          <p className="muted">
            Hum a tune, or enter a few notes on the staff, piano, or keyboard, to search ~70,000 public-domain scores in any key.
          </p>
        </div>

        <section className="query-col" aria-label="Melody query">
          <div className="panel">
            <div className="panel-head">
              <h2 className="panel-title">Melody</h2>
              <div className="examples">
                <span className="muted small">Try:</span>
                {EXAMPLES.map((ex) => (
                  <button
                    key={ex.label}
                    type="button"
                    className="link small"
                    title={ex.hint}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => dispatch({ type: 'load', notes: ex.notes })}
                  >
                    {ex.label}
                  </button>
                ))}
              </div>
            </div>
            <HumRecorder humming={humming} onStart={startHumming} />
            <NoteInputToolbar
              value={q.value}
              dotted={q.dotted}
              tripletActive={q.tripletEntry !== null}
              tripletAllowed={canMakeTriplet(q)}
              dotDisabled={targetNote?.triplet !== undefined}
              rhythmLocked={range !== null && range[1] > range[0]}
              onTriplet={() => dispatch({ type: 'makeTriplet' })}
              editingSelected={q.selected !== null}
              selectedCount={range ? range[1] - range[0] + 1 : 0}
              onRemove={() => dispatch({ type: 'backspace' })}
              canUndo={canUndo(q)}
              canRedo={canRedo(q)}
              keyFifths={q.keyFifths}
              timeSig={q.timeSig}
              clef={q.clef}
              onValue={(value) => dispatch({ type: 'setDuration', value })}
              onToggleDot={() => dispatch({ type: 'toggleDot' })}
              onRest={() => dispatch({ type: 'addRest' })}
              onAccidental={(kind) => dispatch({ type: 'accidental', kind })}
              onUndo={() => dispatch({ type: 'undo' })}
              onRedo={() => dispatch({ type: 'redo' })}
              onKey={(fifths) => dispatch({ type: 'setKey', fifths })}
              onTimeSig={(timeSig) => dispatch({ type: 'setTimeSig', timeSig })}
              onClef={(clef) => dispatch({ type: 'setClef', clef })}
            />
            <StaffEditor
              notes={q.notes}
              selected={q.selected}
              range={selectionRange(q)}
              cursor={q.cursor}
              value={q.value}
              keyFifths={q.keyFifths}
              timeSig={q.timeSig}
              clef={q.clef}
              playingIndex={playback.playingId === QUERY_PLAY_ID ? playback.activeIndex : null}
              onInsert={(midi) => {
                skipNextSoundPreview.current = true
                void previewNote(midi, 0.5)
                dispatch({ type: 'insertNote', midi })
              }}
              onSelect={(index, extend) => dispatch({ type: 'select', index, extend })}
              onSetPitch={(index, midi) => dispatch({ type: 'setPitch', index, midi })}
              onPreview={(midi) => void previewNote(midi, 0.5)}
            />
            <div className="staff-status muted">
              <span aria-live="polite">
                {range && range[1] > range[0]
                  ? `Notes ${range[0] + 1}–${range[1] + 1} selected — ↑/↓ move them, Backspace deletes, Esc for one note`
                  : q.tripletEntry
                    ? 'Triplet — type the next note (A–G, or 0 for a rest)'
                    : targetSummary
                      ? `${targetSummary} — A–G or a staff click adds after it; ${targetNote?.triplet === undefined ? '1–7, . and T change it; ' : ''}Shift+←/→ selects more`
                      : 'Click the staff or type A–G to add notes'}
              </span>
              <span className="staff-count">
                {q.notes.length} {q.notes.length === 1 ? 'note' : 'notes'}
              </span>
            </div>
            <PianoKeyboard
              active={keyboardActive}
              onNote={(midi) => {
                skipNextSoundPreview.current = true
                void previewNote(midi, Math.min(1, durRef.current))
                dispatch({ type: 'addNote', midi })
              }}
              open={pianoOpen}
              onToggle={() => setPianoOpen((o) => !o)}
              replacing={false}
            />
            {q.notes.length >= MAX_QUERY_NOTES && (
              <p className="warn small">A query can have at most {MAX_QUERY_NOTES} notes.</p>
            )}
            <QueryBar
              mode={mode}
              onMode={changeMode}
              pitchedCount={pitched}
              noteCount={q.notes.length}
              playing={playback.playingId === QUERY_PLAY_ID}
              searching={searchState.status === 'loading'}
              onPlay={togglePlayQuery}
              onSearch={() => void runSearch()}
              onClear={() => dispatch({ type: 'clear' })}
            />
          </div>
          <div className="query-aux">
          <FiltersPanel facets={facets} error={facets ? null : (healthDownMsg ?? facetsError)} filters={filters} onChange={changeFilters} />
          <details className="panel shortcuts">
            <summary>
              <span className="caret" aria-hidden="true">
                ▸
              </span>
              <span className="panel-title">Keyboard shortcuts</span>
            </summary>
            <p className="muted small">MuseScore-style note input.</p>
            <dl>
              {SHORTCUTS.map((sc) => (
                <Fragment key={sc.action}>
                  <dt>
                    {sc.keys.map((combo, i) => (
                      <Fragment key={i}>
                        {i > 0 && (sc.keys.length === 2 && combo.length === 1 && sc.keys[0][0] === '1' ? '–' : ' / ')}
                        {combo.map((k, j) => (
                          <Fragment key={j}>
                            {j > 0 && '+'}
                            <kbd>{k}</kbd>
                          </Fragment>
                        ))}
                      </Fragment>
                    ))}
                  </dt>
                  <dd>{sc.action}</dd>
                </Fragment>
              ))}
              <dt>Mouse</dt>
              <dd>In note input, hover to preview and click to add; click a note to select, drag it up/down to change pitch</dd>
            </dl>
          </details>
          </div>
        </section>

        <section className="results-col" aria-label="Results" aria-live="polite" ref={resultsRef}>
          <h2 className="sr-only">Search results</h2>
          <ResultsList
            state={searchState}
            playback={playback}
            onRetry={() => void runSearch()}
            hasFilters={filterCount > 0}
          />
        </section>

        <AboutSection />
      </main>

      <footer className="site-footer">
        <span>
          Scores from{' '}
          <a href="https://arxiv.org/abs/2409.10831" target="_blank" rel="noopener noreferrer">
            PDMX
          </a>{' '}
          (public domain MusicXML)
        </span>
        <span>
          Open source (MIT) on{' '}
          <a href={REPO_URL} target="_blank" rel="noopener noreferrer">
            GitHub
          </a>
        </span>
      </footer>
    </div>
  )
}

const REPO_URL = 'https://github.com/aryanjverma/musisearch'

const FAQ_ITEMS = [
  {
    q: 'How do I find a song or sheet music by its melody?',
    a: 'Enter at least four pitched notes on the staff editor, click the on-screen piano keyboard, or type note letters A–G on your computer keyboard, then press Search (or Enter). musisearch searches ~70,000 scores and shows the exact matching bars as rendered sheet music with playback.',
  },
  {
    q: 'What is the difference between Exact match and Relative match?',
    a: 'Exact match finds the same pitches you entered, in any octave. Relative match compares the steps between notes, so it finds the melody even if you remember it starting on a different note, and reports how far it is transposed.',
  },
  {
    q: 'What if I remember a wrong note or approximate rhythm?',
    a: 'Search tolerates wrong, extra, and missing notes using local alignment, and compares rhythm as ratios between note lengths rather than exact tempo. You can also narrow results by instrument, key signature, time signature, tempo, or genre.',
  },
  {
    q: 'Where do the sheet music scores come from?',
    a: 'The catalog comes from the public-domain/CC0 subset of PDMX, a large-scale dataset of MusicXML scores covering piano, voice, strings, woodwinds, brass, guitar, and ensembles. musisearch keeps one arrangement per song.',
  },
  {
    q: 'Is musisearch free and open source?',
    a: 'Yes. musisearch is completely free to use online with no sign-up required, and its source code is MIT-licensed on GitHub.',
  },
] as const

function AboutSection() {
  return (
    <section className="panel about" aria-labelledby="about-heading">
      <div className="about-grid">
        <div className="about-col">
          <h2 id="about-heading">About musisearch</h2>
          <p>
            musisearch is a free melody finder for searching sheet music by melody or notes online. Enter a tune you
            have in mind and it scans ~70,000 public-domain scores—piano, voice, strings, woodwinds, brass, guitar,
            and ensembles—to show the exact bars where that passage appears.
          </p>
          <p>
            Unlike audio song-recognition apps, it matches written notation directly. It checks the top line, bass
            line, inner voices, and every part of an ensemble, highlights the matching measures in rendered sheet
            music, and lets you play them back right in your browser.
          </p>
          <h3 className="about-subhead">How it works</h3>
          <ol className="about-steps">
            <li>
              <strong>Enter a melody.</strong> Hum it into your microphone, click notes onto the staff editor, tap the on-screen piano, or type
              letters <kbd>A</kbd>–<kbd>G</kbd> on your keyboard (plus rhythm and rests).
            </li>
            <li>
              <strong>Pick a match mode.</strong> Use <em>Relative match</em> to find a melody starting on any note, or{' '}
              <em>Exact match</em> to match the exact pitches you entered.
            </li>
            <li>
              <strong>Refine and listen.</strong> Filter by instrument, key signature, time signature, tempo, or
              genre, then inspect the highlighted bars and press Play to verify the match.
            </li>
          </ol>
          <p className="muted small">
            Scores come from the public-domain/CC0 subset of{' '}
            <a href="https://arxiv.org/abs/2409.10831" target="_blank" rel="noopener noreferrer">
              PDMX
            </a>
            . Free, no sign-up, and open source (MIT) on{' '}
            <a href={REPO_URL} target="_blank" rel="noopener noreferrer">
              GitHub
            </a>
            .
          </p>
        </div>

        <div className="about-col about-faq">
          <h2>Frequently asked questions</h2>
          <dl>
            {FAQ_ITEMS.map((item) => (
              <Fragment key={item.q}>
                <dt>{item.q}</dt>
                <dd>{item.a}</dd>
              </Fragment>
            ))}
          </dl>
        </div>
      </div>
    </section>
  )
}

function GitHubMark() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" fill="currentColor">
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z" />
    </svg>
  )
}

function HealthStatus({ health }: { health: Health }) {
  if (health.status === 'checking') return <span className="status-text">Connecting…</span>
  if (health.status === 'down')
    return (
      <span className="status-text pill bad" title={health.message}>
        Server offline
      </span>
    )
  const d = health.data
  return (
    <span
      className="status-text"
      title={`${d.lineCount.toLocaleString()} lines · ${d.noteCount.toLocaleString()} notes · index built in ${d.buildMs} ms · v${d.version}`}
    >
      {d.songCount.toLocaleString()} scores
      {MOCK_MODE ? ' (mock)' : ''}
    </span>
  )
}
