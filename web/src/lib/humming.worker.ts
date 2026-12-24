import { transcribe } from './humming'

/** Transcription takes up to a second or two on a phone, so it runs off the main thread. */
self.onmessage = (e: MessageEvent<{ samples: Float32Array; sampleRate: number }>) => {
  self.postMessage(transcribe(e.data.samples, e.data.sampleRate))
}
