import { useCallback, useEffect, useRef, useState } from 'react'
import type { TranscribedNote } from '../lib/humming'
import { setMicrophoneSession } from './usePlayback'

export const MAX_HUM_SECONDS = 20
const DECODE_RATE = 44100

export type HumState =
  | { status: 'idle'; error: string | null }
  | { status: 'starting' }
  | { status: 'recording'; stream: MediaStream; startedAt: number }
  | { status: 'transcribing' }

const IDLE: HumState = { status: 'idle', error: null }

function microphoneError(e: unknown): string {
  const name = e instanceof Error ? e.name : ''
  if (name === 'NotAllowedError' || name === 'SecurityError')
    return 'Microphone access is blocked. Allow it for this site in your browser settings, then try again.'
  if (name === 'NotFoundError') return 'No microphone found.'
  if (name === 'NotReadableError') return 'The microphone is in use by another app.'
  return 'Could not start recording.'
}

function transcribeInWorker(samples: Float32Array, sampleRate: number): Promise<TranscribedNote[]> {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('../lib/humming.worker.ts', import.meta.url), { type: 'module' })
    worker.onmessage = (e: MessageEvent<TranscribedNote[]>) => {
      worker.terminate()
      resolve(e.data)
    }
    worker.onerror = (e) => {
      worker.terminate()
      reject(new Error(e.message))
    }
    worker.postMessage({ samples, sampleRate }, [samples.buffer])
  })
}

/** Records the microphone and turns it into notes on this device; the audio is never uploaded. */
export function useHumming(onNotes: (notes: TranscribedNote[]) => void) {
  const [state, setState] = useState<HumState>(IDLE)
  const recorder = useRef<MediaRecorder | null>(null)
  /** Bumped on every start and cancel, so results of an abandoned recording are ignored. */
  const generation = useRef(0)
  /** The latest start(): only it may switch the audio session back, so a quick restart keeps the microphone. */
  const micOwner = useRef(0)
  const onNotesRef = useRef(onNotes)
  useEffect(() => {
    onNotesRef.current = onNotes
  }, [onNotes])

  const finish = useCallback(() => {
    if (recorder.current?.state === 'recording') recorder.current.stop()
  }, [])

  const cancel = useCallback(() => {
    generation.current += 1
    finish()
    setState(IDLE)
  }, [finish])

  const start = useCallback(async () => {
    const gen = ++generation.current
    const stale = () => generation.current !== gen
    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === 'undefined') {
      setState({ status: 'idle', error: 'This browser cannot record audio.' })
      return
    }
    setState({ status: 'starting' })
    micOwner.current = gen
    setMicrophoneSession(true)
    let stream: MediaStream | null = null
    const release = () => {
      stream?.getTracks().forEach((t) => t.stop())
      if (micOwner.current === gen) setMicrophoneSession(false)
    }
    try {
      // Voice-call processing gates and warps held notes.
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false },
      })
      if (stale()) return release()
      const rec = new MediaRecorder(stream)
      recorder.current = rec
      const chunks: Blob[] = []
      rec.ondataavailable = (e) => chunks.push(e.data)
      const timer = window.setTimeout(finish, MAX_HUM_SECONDS * 1000)
      rec.onstop = async () => {
        clearTimeout(timer)
        release()
        if (stale()) return
        setState({ status: 'transcribing' })
        try {
          const encoded = await new Blob(chunks, { type: rec.mimeType }).arrayBuffer()
          const audio = await new OfflineAudioContext(1, 1, DECODE_RATE).decodeAudioData(encoded)
          const notes = await transcribeInWorker(audio.getChannelData(0).slice(), audio.sampleRate)
          if (stale()) return
          if (notes.some((n) => n.midi !== null)) {
            setState(IDLE)
            onNotesRef.current(notes)
          } else setState({ status: 'idle', error: 'No melody heard. Try again a little louder or closer to the microphone.' })
        } catch {
          if (!stale()) setState({ status: 'idle', error: 'Could not read the recording. Please try again.' })
        }
      }
      rec.start()
      setState({ status: 'recording', stream, startedAt: performance.now() })
    } catch (e) {
      release()
      if (!stale()) setState({ status: 'idle', error: microphoneError(e) })
    }
  }, [finish])

  useEffect(() => cancel, [cancel])

  return { state, start, finish, cancel }
}

export type Humming = ReturnType<typeof useHumming>
