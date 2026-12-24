import { useEffect, useRef, useState } from 'react'
import { MAX_HUM_SECONDS, type Humming } from '../../hooks/useHumming'

/** Live input level (0..1) and seconds elapsed, so people can see the microphone hears them. */
function RecordingMeter({ stream, startedAt }: { stream: MediaStream; startedAt: number }) {
  const bar = useRef<HTMLSpanElement | null>(null)
  const [seconds, setSeconds] = useState(0)
  useEffect(() => {
    const ctx = new AudioContext()
    void ctx.resume()
    const analyser = ctx.createAnalyser()
    ctx.createMediaStreamSource(stream).connect(analyser)
    const data = new Float32Array(analyser.fftSize)
    let raf = 0
    const draw = () => {
      analyser.getFloatTimeDomainData(data)
      const rms = Math.sqrt(data.reduce((s, v) => s + v * v, 0) / data.length)
      const level = Math.max(0, Math.min(1, (20 * Math.log10(rms + 1e-6) + 60) / 50))
      if (bar.current) bar.current.style.transform = `scaleX(${level})`
      setSeconds(Math.floor((performance.now() - startedAt) / 1000))
      raf = requestAnimationFrame(draw)
    }
    draw()
    return () => {
      cancelAnimationFrame(raf)
      void ctx.close()
    }
  }, [stream, startedAt])
  return (
    <>
      <span className="hum-level" aria-hidden="true">
        <span ref={bar} />
      </span>
      <span className="muted small hum-time">
        {seconds} / {MAX_HUM_SECONDS} s
      </span>
    </>
  )
}

export function HumRecorder({ humming, onStart }: { humming: Humming; onStart: () => void }) {
  const { state, finish, cancel } = humming
  const recording = state.status === 'recording'
  const busy = state.status === 'starting' || state.status === 'transcribing'
  return (
    <div className="hum">
      <button
        type="button"
        className={`btn ${recording ? 'recording' : ''}`}
        disabled={busy}
        onMouseDown={(e) => e.preventDefault()}
        onClick={recording ? finish : onStart}
      >
        <svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true">
          {recording ? (
            <rect x="5" y="5" width="10" height="10" rx="1.5" fill="currentColor" />
          ) : (
            <path d="M10 2.5a2.5 2.5 0 00-2.5 2.5v5a2.5 2.5 0 005 0V5A2.5 2.5 0 0010 2.5zM4.5 9.5a5.5 5.5 0 0011 0M10 15v3" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
          )}
        </svg>
        {recording ? 'Stop and search' : 'Hum a melody'}
      </button>
      {recording ? (
        <>
          <RecordingMeter stream={state.stream} startedAt={state.startedAt} />
          <button type="button" className="btn text" onMouseDown={(e) => e.preventDefault()} onClick={cancel}>
            Cancel
          </button>
        </>
      ) : (
        <span className={`small ${state.status === 'idle' && state.error ? 'warn' : 'muted'}`} role="status">
          {state.status === 'starting'
            ? 'Waiting for the microphone…'
            : state.status === 'transcribing'
              ? 'Finding the notes…'
              : ((state.status === 'idle' && state.error) || 'Hum or sing one line; “da da da” works best. Audio stays on your device.')}
        </span>
      )}
    </div>
  )
}
