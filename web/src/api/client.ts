import { ApiError, apiErrorFromResponse, isLocalApiBase, networkError, timeoutError } from './errors'
import type {
  FacetsResponse,
  HealthResponse,
  LineNotesResponse,
  SearchRequest,
  SearchResponse,
  SongDetail,
  SongsResponse,
  SongSummary,
} from './types'

export { ApiError, errorMessage } from './errors'

/**
 * Fixture data instead of the server (`npm run dev:mock`). Never in production builds: `import.meta.env.PROD`
 * is a build-time constant, so the mock module is tree-shaken out of `vite build` even if VITE_MOCK is set.
 */
export const MOCK_MODE = !import.meta.env.PROD && (import.meta.env.VITE_MOCK === '1' || import.meta.env.VITE_MOCK === 'true')
export const API_BASE = String(import.meta.env.VITE_API_BASE || 'http://localhost:8080').replace(/\/+$/, '')
/** The API runs on this machine (local development): errors may include setup hints. */
export const API_IS_LOCAL = isLocalApiBase(API_BASE)

/** Give up on a request that hasn't completed in this long (cold starts, overloaded server). */
const REQUEST_TIMEOUT_MS = 20_000

async function toApiError(res: Response): Promise<ApiError> {
  const text = await res.text().catch(() => '')
  return apiErrorFromResponse(res.status, res.statusText, text, res.headers.get('Retry-After'))
}

/**
 * fetch + JSON with the API's error handling. A caller's `signal` aborting rethrows the AbortError; the
 * request's own timeout becomes ApiError "timeout"; any other failure to get a response is ApiError "network".
 */
async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const outer = init.signal ?? undefined
  const ctrl = new AbortController()
  const forward = () => ctrl.abort(outer?.reason)
  if (outer?.aborted) forward()
  else outer?.addEventListener('abort', forward, { once: true })
  let timedOut = false
  const timer = setTimeout(() => {
    timedOut = true
    ctrl.abort()
  }, REQUEST_TIMEOUT_MS)
  try {
    const res = await fetch(API_BASE + path, { ...init, signal: ctrl.signal })
    if (!res.ok) throw await toApiError(res)
    return (await res.json()) as T
  } catch (e) {
    if (e instanceof ApiError) throw e
    if (outer?.aborted) throw e
    if (timedOut) throw timeoutError()
    throw networkError(API_BASE)
  } finally {
    clearTimeout(timer)
    outer?.removeEventListener('abort', forward)
  }
}

function qs(params: Record<string, string | number | undefined | null>): string {
  const u = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') u.set(k, String(v))
  const s = u.toString()
  return s ? `?${s}` : ''
}

// Mock implementation is loaded lazily, and only in dev with VITE_MOCK=1, so it never reaches the production bundle.
const mock = MOCK_MODE ? import('./mock') : null

export async function getHealth(): Promise<HealthResponse> {
  if (mock) return (await mock).mockHealth()
  return request('/api/health')
}

export async function listSongs(params: { q?: string; genre?: string } = {}): Promise<SongsResponse> {
  if (mock) return (await mock).mockListSongs(params)
  return request(`/api/songs${qs(params)}`)
}

export async function getSong(id: string): Promise<SongDetail> {
  if (mock) return (await mock).mockGetSong(id)
  return request(`/api/songs/${encodeURIComponent(id)}`)
}

export async function getFacets(): Promise<FacetsResponse> {
  if (mock) return (await mock).mockFacets()
  return request('/api/facets')
}

export async function getLineNotes(
  songId: string,
  lineId: number,
  range: { fromMeasure?: number; toMeasure?: number } = {},
): Promise<LineNotesResponse> {
  if (mock) return (await mock).mockLineNotes(songId, lineId, range)
  return request(`/api/songs/${encodeURIComponent(songId)}/lines/${lineId}/notes${qs(range)}`)
}

export async function search(req: SearchRequest, signal?: AbortSignal): Promise<SearchResponse> {
  if (mock) return (await mock).mockSearch(req, signal)
  return request('/api/search', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(req),
    signal,
  })
}

/** Absolute URL of a song's raw file (SongSummary.fileUrl is a server-relative path). */
export function fileUrl(song: Pick<SongSummary, 'fileUrl'>): string {
  if (/^https?:\/\//.test(song.fileUrl)) return song.fileUrl
  return API_BASE + song.fileUrl
}

const fileCache = new Map<string, Promise<string | Blob>>()

/**
 * Fetch a song's score file once per song: text for MusicXML, a Blob for compressed .mxl.
 * Failed fetches are evicted so they can be retried.
 */
export function fetchSongFile(song: SongSummary): Promise<string | Blob> {
  const cached = fileCache.get(song.id)
  if (cached) return cached
  const p = (async (): Promise<string | Blob> => {
    if (mock) return (await mock).mockFile(song.id)
    let res: Response
    try {
      res = await fetch(fileUrl(song))
    } catch {
      throw new ApiError(0, 'network', `Can't download ${song.fileName}.`)
    }
    if (!res.ok) throw await toApiError(res)
    return song.fileName.toLowerCase().endsWith('.mxl') ? res.blob() : res.text()
  })()
  fileCache.set(song.id, p)
  p.catch(() => fileCache.delete(song.id))
  return p
}
