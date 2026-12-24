import { useCallback, useEffect, useRef, useState } from 'react'
import type { PolySynth } from 'tone'
import { quartersToSeconds } from '../lib/music'

const DEFAULT_BPM = 100
const PREFETCH_DELAY_MS = 1500

type ToneModule = typeof import('tone')

let loadedTone: ToneModule | null = null
let toneModule: Promise<ToneModule> | null = null
let sharedAudioContext: AudioContext | null = null
let silentUnlockAudio: HTMLAudioElement | null = null
/** The silent clip played once: iOS now treats the page as playing media. Replaying it could pause other apps' audio. */
let mediaUnlocked = false
let silentWavDataUrl: string | null = null

function getAudioContextCtor(): typeof AudioContext | undefined {
  if (typeof window === 'undefined') return undefined
  return (
    window.AudioContext ??
    (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext
  )
}

function getOrCreateSharedContext(): AudioContext | null {
  const AC = getAudioContextCtor()
  if (!AC) return null
  if (!sharedAudioContext) sharedAudioContext = new AC()
  return sharedAudioContext
}

/** ~50 ms of silence at 8 kHz mono — valid WAV for the iOS HTML-media unlock (audioSession alone is not universal). */
function getSilentWavDataUrl(): string {
  if (silentWavDataUrl) return silentWavDataUrl
  const sampleRate = 8000
  const durationSamples = 400
  const numChannels = 1
  const bitsPerSample = 16
  const blockAlign = (numChannels * bitsPerSample) / 8
  const byteRate = sampleRate * blockAlign
  const dataSize = durationSamples * blockAlign
  const buffer = new ArrayBuffer(44 + dataSize)
  const v = new DataView(buffer)
  const tag = (off: number, s: string) => {
    for (let i = 0; i < s.length; i++) v.setUint8(off + i, s.charCodeAt(i))
  }
  tag(0, 'RIFF')
  v.setUint32(4, 36 + dataSize, true)
  tag(8, 'WAVE')
  tag(12, 'fmt ')
  v.setUint32(16, 16, true)
  v.setUint16(20, 1, true)
  v.setUint16(22, numChannels, true)
  v.setUint32(24, sampleRate, true)
  v.setUint32(28, byteRate, true)
  v.setUint16(32, blockAlign, true)
  v.setUint16(34, bitsPerSample, true)
  tag(36, 'data')
  v.setUint32(40, dataSize, true)
  const bytes = new Uint8Array(buffer)
  let binary = ''
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i])
  silentWavDataUrl = `data:audio/wav;base64,${btoa(binary)}`
  return silentWavDataUrl
}

function contextNeedsUnlock(ctx: AudioContext | null | undefined): boolean {
  return ctx != null && ctx.state !== 'running' && ctx.state !== 'closed'
}

function audioNeedsUnlock(): boolean {
  if (contextNeedsUnlock(getOrCreateSharedContext())) return true
  if (loadedTone) {
    return contextNeedsUnlock(loadedTone.getContext().rawContext as AudioContext)
  }
  return false
}

function attachSharedContext(Tone: ToneModule): void {
  const shared = getOrCreateSharedContext()
  if (!shared) return
  const current = Tone.getContext().rawContext as AudioContext
  if (current !== shared) Tone.setContext(new Tone.Context({ context: shared }))
}

function resumeToneContext(Tone: ToneModule): void {
  const raw = Tone.getContext().rawContext as AudioContext
  if (raw.state === 'suspended') void raw.resume()
  void Tone.start()
}

async function waitForContextRunning(raw: AudioContext): Promise<void> {
  if (raw.state === 'running') return
  await new Promise<void>((resolve) => {
    const check = () => {
      if (raw.state === 'running') {
        raw.removeEventListener('statechange', check)
        resolve()
      }
    }
    raw.addEventListener('statechange', check)
    if (raw.state === 'suspended') void raw.resume()
    check()
    window.setTimeout(() => {
      raw.removeEventListener('statechange', check)
      resolve()
    }, 500)
  })
}

let microphoneInUse = false

/** iOS refuses the microphone while the page's audio session is playback-only, so switch it around recordings. */
export function setMicrophoneSession(on: boolean): void {
  microphoneInUse = on
  setAudioSessionType()
}

function setAudioSessionType(): void {
  try {
    const nav = navigator as Navigator & { audioSession?: { type: string } }
    if (nav.audioSession) nav.audioSession.type = microphoneInUse ? 'play-and-record' : 'playback'
  } catch {
    // ignore
  }
}

/**
 * Resume / unlock Web Audio inside a user-gesture handler (touchend, click, key, mouse down).
 * Must run synchronously at the start of those handlers — before any `await`.
 */
export function unlockAudio(): void {
  setAudioSessionType()

  if (!silentUnlockAudio) {
    silentUnlockAudio = new Audio(getSilentWavDataUrl())
    silentUnlockAudio.preload = 'auto'
  }
  if (!mediaUnlocked) {
    const mediaPlay = silentUnlockAudio.play()
    if (mediaPlay)
      void mediaPlay.then(
        () => {
          mediaUnlocked = true
        },
        () => undefined,
      )
  }

  const ctx = getOrCreateSharedContext()
  if (ctx?.state === 'suspended') void ctx.resume()

  if (loadedTone) resumeToneContext(loadedTone)
  else if (!toneModule) void loadTone().catch(() => undefined)
}

export function unlockAudioIfNeeded(): void {
  if (audioNeedsUnlock()) unlockAudio()
}

function loadTone(): Promise<ToneModule> {
  if (!toneModule) {
    toneModule = import('tone').then((m) => {
      attachSharedContext(m)
      loadedTone = m
      resumeToneContext(m)
      return m
    })
  }
  return toneModule
}

if (import.meta.env.DEV) {
  ;(globalThis as typeof globalThis & { __musisearchToneContextState?: () => Promise<string> }).__musisearchToneContextState =
    async () => {
      const Tone = loadedTone ?? (await loadTone())
      return Tone.getContext().state
    }
}

function prefetchTone() {
  if (loadedTone || toneModule) return
  void loadTone().catch(() => undefined)
}

function makeSynth(Tone: ToneModule): PolySynth {
  const synth = new Tone.PolySynth(Tone.Synth, {
    oscillator: { type: 'triangle' },
    envelope: { attack: 0.005, decay: 0.25, sustain: 0.35, release: 0.6 },
  })
  synth.volume.value = -8
  return synth.toDestination()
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

const ACTIVATION_LISTENER_OPTIONS: AddEventListenerOptions = { capture: true, passive: true }

/**
 * Tone.js playback: split out of the initial bundle and prefetched once the page is idle.
 * `unlockAudio()` runs on activation-triggering events and at the start of play / preview handlers.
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

  // Resume after background / interrupted state on activation events (not pointerdown — touch is not activating).
  useEffect(() => {
    const onActivatingGesture = () => {
      unlockAudioIfNeeded()
    }
    const activationEvents = ['pointerup', 'touchend', 'click', 'keydown'] as const
    for (const ev of activationEvents) {
      window.addEventListener(ev, onActivatingGesture, ACTIVATION_LISTENER_OPTIONS)
    }

    let idleId: number | undefined
    const delayId = window.setTimeout(() => {
      if (loadedTone || toneModule) return
      if (typeof window.requestIdleCallback === 'function') {
        idleId = window.requestIdleCallback(() => prefetchTone(), { timeout: 2000 })
      } else {
        prefetchTone()
      }
    }, PREFETCH_DELAY_MS)

    return () => {
      for (const ev of activationEvents) {
        window.removeEventListener(ev, onActivatingGesture, ACTIVATION_LISTENER_OPTIONS)
      }
      window.clearTimeout(delayId)
      if (idleId !== undefined && typeof window.cancelIdleCallback === 'function') {
        window.cancelIdleCallback(idleId)
      }
    }
  }, [])

  const play = useCallback(
    async (id: string, events: PlayEvent[], bpm = DEFAULT_BPM) => {
      unlockAudio()
      stop()
      if (events.length === 0) return
      const gen = playGen.current
      const Tone = loadedTone ?? (await loadTone())
      if (playGen.current !== gen) return
      await Tone.start()
      await waitForContextRunning(Tone.getContext().rawContext as AudioContext)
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
    unlockAudio()
    const Tone = loadedTone ?? (await loadTone())
    await Tone.start()
    const raw = Tone.getContext().rawContext as AudioContext
    await waitForContextRunning(raw)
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
