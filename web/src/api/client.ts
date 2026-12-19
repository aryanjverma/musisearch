import type {
  ApiErrorBody,
  FacetsResponse,
  HealthResponse,
  LineNotesResponse,
  SearchRequest,
  SearchResponse,
  SongDetail,
  SongsResponse,
  SongSummary,
} from './types'

export const MOCK_MODE = import.meta.env.VITE_MOCK === '1' || import.meta.env.VITE_MOCK === 'true'
export const API_BASE = String(import.meta.env.VITE_API_BASE || 'http://localhost:8080').replace(/\/+$/, '')

/** An error from the API (status + code from the §4 error body), or a network failure (status 0, code "network"). */
export class ApiError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }
}

function isErrorBody(x: unknown): x is ApiErrorBody {
  if (typeof x !== 'object' || x === null) return false
  const e = (x as { error?: unknown }).error
  return typeof e === 'object' && e !== null && typeof (e as { message?: unknown }).message === 'string'
}

async function toApiError(res: Response): Promise<ApiError> {
  const text = await res.text().catch(() => '')
  try {
    const body: unknown = JSON.parse(text)
    if (isErrorBody(body)) return new ApiError(res.status, body.error.code, body.error.message)
  } catch {
    // not JSON
  }
  const code = res.status === 404 ? 'not_found' : res.status >= 500 ? 'internal' : 'bad_request'
  return new ApiError(res.status, code, text.trim() || `${res.status} ${res.statusText}`)
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  let res: Response
  try {
    res = await fetch(API_BASE + path, init)
  } catch (e) {
    if ((e as Error).name === 'AbortError') throw e
    throw new ApiError(0, 'network', `Can't reach the musisearch server at ${API_BASE}. Is it running?`)
  }
  if (!res.ok) throw await toApiError(res)
  return (await res.json()) as T
}

function qs(params: Record<string, string | number | undefined | null>): string {
  const u = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') u.set(k, String(v))
  const s = u.toString()
  return s ? `?${s}` : ''
}

// Mock implementation is loaded lazily so it isn't in the production bundle unless VITE_MOCK=1.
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

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === 'query_too_short') return `Query too short: ${e.message}`
    return e.message
  }
  if (e instanceof Error) return e.message
  return String(e)
}
