import { useEffect, useRef, useState } from 'react'
import type { OpenSheetMusicDisplay } from 'opensheetmusicdisplay'
import { errorMessage, fetchSongFile, getSong, songFileUrl } from '../api/client'
import type { SongSummary } from '../api/types'
import { instrumentLabel, songMetaBits } from '../lib/format'
import { createOsmd } from '../lib/osmd'
import { backToSearch, navigate, scorePath } from '../lib/route'

type Status = { kind: 'loading' } | { kind: 'ready' } | { kind: 'error'; message: string }

/** Narrow screens get a smaller engraving so a system fits without sideways scrolling. */
const zoomFor = (width: number) => (width < 520 ? 0.55 : width < 900 ? 0.75 : 0.9)

/** "/score/<song-name>/<id>": the whole score of one song. Mounted with `key={songId}`, so state starts fresh per song. */
export default function ScorePage({ songId }: { songId: string }) {
  const [song, setSong] = useState<SongSummary | null>(null)
  const [status, setStatus] = useState<Status>({ kind: 'loading' })
  const hostRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    window.scrollTo(0, 0)
    const prevTitle = document.title
    const ctrl = new AbortController()
    let osmd: OpenSheetMusicDisplay | null = null
    let cancelled = false
    ;(async () => {
      try {
        const s = await getSong(songId, ctrl.signal)
        if (cancelled) return
        setSong(s)
        document.title = `${s.title}${s.composer ? ` – ${s.composer}` : ''} | Sheet music | musisearch`
        // Fix up the song-name part of the URL (old or hand-typed links).
        const canonical = scorePath(s)
        if (window.location.pathname !== canonical) navigate(canonical, { replace: true })
        if (s.format !== 'musicxml') throw new Error('This score is a MIDI file and can’t be shown as sheet music.')
        const content = await fetchSongFile(s)
        const host = hostRef.current
        if (cancelled || !host) return
        osmd = await createOsmd(host, {
          autoResize: true,
          drawPartNames: true,
          drawMetronomeMarks: true,
          drawingParameters: 'default',
        })
        await osmd.load(content)
        if (cancelled) return
        osmd.Zoom = zoomFor(host.clientWidth)
        osmd.render()
        setStatus({ kind: 'ready' })
      } catch (e) {
        if (cancelled) return
        console.warn(`score page for ${songId} failed`, e)
        setStatus({ kind: 'error', message: e instanceof Error && !('code' in e) ? e.message : errorMessage(e) })
      }
    })()
    return () => {
      cancelled = true
      ctrl.abort()
      document.title = prevTitle
      try {
        osmd?.clear()
      } catch {
        // already disposed
      }
    }
  }, [songId])

  const meta = song ? [instrumentLabel(song.instruments), ...songMetaBits(song), `${song.measureCount} measures`].filter(Boolean) : []

  return (
    <div className="app score-page">
      <header className="topbar">
        <div className="brand">
          <a className="brand-name" href="/" onClick={(e) => { e.preventDefault(); backToSearch() }}>
            musisearch
          </a>
        </div>
      </header>
      <main className="layout">
        <div>
          <button type="button" className="btn text small back-link" onClick={backToSearch}>
            ← Back to search
          </button>
        </div>
        <div className="score-head">
          <div className="score-title">
            <h1>{song ? song.title : status.kind === 'error' ? 'Score unavailable' : 'Loading score…'}</h1>
            {song && <p className="muted">{song.composer ?? 'Unknown composer'}</p>}
            {meta.length > 0 && <p className="muted small">{meta.join(' · ')}</p>}
          </div>
          {song && (
            <a className="btn small" href={songFileUrl(song)} download={song.fileName}>
              Download {song.format === 'musicxml' ? 'MusicXML' : 'MIDI'}
            </a>
          )}
        </div>
        {status.kind === 'error' && (
          <p className="error" role="alert">
            {status.message}
          </p>
        )}
        <div className="excerpt score-full" hidden={status.kind === 'error'}>
          {status.kind === 'loading' && song && song.measureCount * Math.max(1, song.lineCount) > 1500 && (
            <p className="muted small">Large score ({song.measureCount} measures) — this can take a little while to draw.</p>
          )}
          {status.kind === 'loading' && <div className="skeleton" aria-label="Loading score" />}
          <div ref={hostRef} className="osmd-host" />
        </div>
      </main>
    </div>
  )
}
