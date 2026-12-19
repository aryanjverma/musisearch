import { useEffect, useRef, useState, type ReactNode } from 'react'
import type { OpenSheetMusicDisplay } from 'opensheetmusicdisplay'
import { errorMessage, fetchSongFile } from '../../api/client'
import type { SearchResult } from '../../api/types'
import { useInView } from '../../hooks/useInView'
import { createOsmd, highlightMeasures, setDrawRange } from '../../lib/osmd'

interface Props {
  result: SearchResult
  /** rendered instead if the score can't be loaded or drawn */
  fallback: ReactNode
}

type Status = 'idle' | 'loading' | 'ready' | 'error'

/** The matched measures (±1 for context) engraved with OSMD, matched measures highlighted. Renders when scrolled into view. */
export function ScoreExcerpt({ result, fallback }: Props) {
  const { ref, inView } = useInView<HTMLDivElement>()
  const hostRef = useRef<HTMLDivElement>(null)
  const [status, setStatus] = useState<Status>('idle')
  const [error, setError] = useState<string | null>(null)
  const { song, span, line } = result

  useEffect(() => {
    if (!inView) return
    const host = hostRef.current
    if (!host) return
    let cancelled = false
    let osmd: OpenSheetMusicDisplay | null = null
    setStatus('loading')
    ;(async () => {
      try {
        const content = await fetchSongFile(song)
        if (cancelled) return
        osmd = await createOsmd(host, {
          autoResize: true,
          // A render replaces the SVG, so highlights are re-added after every one (incl. resizes).
          onRender: () => {
            if (osmd) highlightMeasures(osmd, span.startMeasure, span.endMeasure, line.part, line.staff)
          },
        })
        await osmd.load(content)
        if (cancelled) return
        setDrawRange(osmd, span.startMeasure - 1, span.endMeasure + 1)
        osmd.Zoom = 0.72
        osmd.render()
        setStatus('ready')
      } catch (e) {
        if (cancelled) return
        console.warn(`score excerpt for ${song.id} failed`, e)
        setError(errorMessage(e))
        setStatus('error')
      }
    })()
    return () => {
      cancelled = true
      try {
        osmd?.clear()
      } catch {
        // already disposed
      }
    }
  }, [inView, song, span.startMeasure, span.endMeasure, line.part, line.staff])

  return (
    <div ref={ref} className="excerpt score-excerpt">
      {status === 'error' ? (
        <>
          <p className="muted tiny-text">Couldn’t render the score ({error}); showing the notes instead.</p>
          {fallback}
        </>
      ) : (
        <>
          {status !== 'ready' && <div className="skeleton" aria-label="Loading score" />}
          <div ref={hostRef} className="osmd-host" />
        </>
      )}
    </div>
  )
}
