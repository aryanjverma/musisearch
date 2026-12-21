import { useCallback, useEffect, useRef, useState } from 'react'
import type { PolySynth } from 'tone'
import { quartersToSeconds } from '../lib/music'

const DEFAULT_BPM = 100
const PREFETCH_DELAY_MS = 1500

type ToneModule = typeof import('tone')

let loadedTone: ToneModule | null = null
let toneModule: Promise<ToneModule> | null = null
function loadTone(): Promise<ToneModule> {
  if (!toneModule) {
    toneModule = import('tone').then((m) => {
      loadedTone = m
      return m
    })
  }
  return toneModule
}

function prefetchTone() {
  if (loadedTone || toneModule) return
  void loadTone().catch(() => undefined)
}

export interface PlayEvent {
  midi: number
  /** start, in quarters from the beginning of the sequence */
  time: number
  /** length in quarters */
  duration: number
  /** index reported to the UI while this note sounds */
  index?: number
}

function makeSynth(Tone: ToneModule): PolySynth {
  const synth = new Tone.PolySynth(Tone.Synth, {
    oscillator: { type: 'triangle' },
    envelope: { attack: 0.005, decay: 0.25, sustain: 0.35, release: 0.6 },
  })
  synth.volume.value = -8
  return synth.toDestination()
}

/**
 * Tone.js playback: split out of the initial bundle and prefetched once the page is idle
 * or on the first user interaction, so Tone.start() runs synchronously inside the gesture.
 * Only one sequence plays at a time; `playingId` identifies it so buttons can show a stop state.
 */
export function usePlayback() {
  const [playingId, setPlayingId] = useState<string | null>(null)
  const [activeIndex, setActiveIndex] = useState<number | null>(null)
  const synthRef = useRef<PolySynth | null>(null)
  const previewRef = useRef<PolySynth | null>(null)
  const timers = useRef<number[]>([])
  const playGen = useRef(0)

  const stop = useCallback(() => {
    playGen.current += 1
    timers.current.forEach((t) => clearTimeout(t))
    timers.current = []
    synthRef.current?.dispose() // disposing cancels every note already scheduled
    synthRef.current = null
    setPlayingId(null)
    setActiveIndex(null)
  }, [])

  // Prefetch Tone after the page settles (idle after a short delay) or on the first gesture.
  useEffect(() => {
    if (loadedTone || toneModule) return
    let idleId: number | undefined
    const removeListeners = () => {
      window.removeEventListener('pointerdown', onFirstGesture)
      window.removeEventListener('keydown', onFirstGesture)
    }
    const onFirstGesture = () => {
      removeListeners()
      prefetchTone()
    }
    window.addEventListener('pointerdown', onFirstGesture, { once: true, passive: true })
    window.addEventListener('keydown', onFirstGesture, { once: true, passive: true })

    const delayId = window.setTimeout(() => {
      if (loadedTone || toneModule) return
      if (typeof window.requestIdleCallback === 'function') {
        idleId = window.requestIdleCallback(() => prefetchTone(), { timeout: 2000 })
      } else {
        prefetchTone()
      }
    }, PREFETCH_DELAY_MS)

    return () => {
      removeListeners()
      window.clearTimeout(delayId)
      if (idleId !== undefined && typeof window.cancelIdleCallback === 'function') {
        window.cancelIdleCallback(idleId)
      }
    }
  }, [])

  const play = useCallback(
    async (id: string, events: PlayEvent[], bpm = DEFAULT_BPM) => {
      stop()
      if (events.length === 0) return
      const gen = playGen.current
      const Tone = loadedTone ?? (await loadTone())
      if (playGen.current !== gen) return
      await Tone.start()
      if (playGen.current !== gen) return
      const synth = makeSynth(Tone)
      synthRef.current = synth
      const t0 = Tone.now() + 0.05
      const first = Math.min(...events.map((e) => e.time))
      let end = 0
      for (const e of events) {
        const start = quartersToSeconds(e.time - first, bpm)
        const dur = Math.max(0.05, quartersToSeconds(e.duration, bpm) * 0.95)
        synth.triggerAttackRelease(Tone.Frequency(e.midi, 'midi').toFrequency(), dur, t0 + start)
        end = Math.max(end, start + dur)
        if (e.index !== undefined) {
          const idx = e.index
          timers.current.push(window.setTimeout(() => setActiveIndex(idx), (start + 0.05) * 1000))
        }
      }
      setPlayingId(id)
      timers.current.push(
        window.setTimeout(() => {
          if (synthRef.current === synth) stop()
        }, (end + 0.8) * 1000),
      )
    },
    [stop],
  )

  /** A short single note, e.g. when a piano key is pressed. */
  const previewNote = useCallback(async (midi: number, quarters = 1, bpm = DEFAULT_BPM) => {
    const Tone = loadedTone ?? (await loadTone())
    await Tone.start()
    if (!previewRef.current) previewRef.current = makeSynth(Tone)
    previewRef.current.triggerAttackRelease(
      Tone.Frequency(midi, 'midi').toFrequency(),
      Math.min(1.2, quartersToSeconds(quarters, bpm)),
    )
  }, [])

  useEffect(
    () => () => {
      stop()
      previewRef.current?.dispose()
      previewRef.current = null
    },
    [stop],
  )

  return { play, stop, previewNote, playingId, activeIndex }
}

export type Playback = ReturnType<typeof usePlayback>

/** Turn a sequence of (midi|null, duration) — rests included — into timed events. */
export function sequenceToEvents(notes: { midi: number | null; duration: number }[]): PlayEvent[] {
  const out: PlayEvent[] = []
  let t = 0
  notes.forEach((n, index) => {
    if (n.midi !== null) out.push({ midi: n.midi, time: t, duration: n.duration, index })
    t += n.duration
  })
  return out
}
