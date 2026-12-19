import { useCallback, useEffect, useRef, useState } from 'react'
import * as Tone from 'tone'
import { quartersToSeconds } from '../lib/music'

export const DEFAULT_BPM = 100

export interface PlayEvent {
  midi: number
  /** start, in quarters from the beginning of the sequence */
  time: number
  /** length in quarters */
  duration: number
  /** index reported to the UI while this note sounds */
  index?: number
}

function makeSynth(): Tone.PolySynth {
  const synth = new Tone.PolySynth(Tone.Synth, {
    oscillator: { type: 'triangle' },
    envelope: { attack: 0.005, decay: 0.25, sustain: 0.35, release: 0.6 },
  })
  synth.volume.value = -8
  return synth.toDestination()
}

/**
 * Tone.js playback. The audio context is started on the first call (which must come from a user gesture: click or key).
 * Only one sequence plays at a time; `playingId` identifies it so buttons can show a stop state.
 */
export function usePlayback() {
  const [playingId, setPlayingId] = useState<string | null>(null)
  const [activeIndex, setActiveIndex] = useState<number | null>(null)
  const synthRef = useRef<Tone.PolySynth | null>(null)
  const previewRef = useRef<Tone.PolySynth | null>(null)
  const timers = useRef<number[]>([])

  const stop = useCallback(() => {
    timers.current.forEach((t) => clearTimeout(t))
    timers.current = []
    synthRef.current?.dispose() // disposing cancels every note already scheduled
    synthRef.current = null
    setPlayingId(null)
    setActiveIndex(null)
  }, [])

  const play = useCallback(
    async (id: string, events: PlayEvent[], bpm = DEFAULT_BPM) => {
      stop()
      if (events.length === 0) return
      await Tone.start()
      const synth = makeSynth()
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
    await Tone.start()
    if (!previewRef.current) previewRef.current = makeSynth()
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
