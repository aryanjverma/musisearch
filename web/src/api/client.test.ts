import { afterEach, describe, expect, it, vi } from 'vitest'
import { API_BASE, API_IS_LOCAL, ApiError, MOCK_MODE, search } from './client'
import type { SearchRequest } from './types'

const req: SearchRequest = { notes: [], mode: 'exact', filters: {}, limit: 20 }

afterEach(() => {
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

describe('API client', () => {
  it('defaults to the local server without mock data', () => {
    expect(API_BASE).toBe('http://localhost:8080')
    expect(API_IS_LOCAL).toBe(true)
    expect(MOCK_MODE).toBe(false)
  })

  it('turns a failed fetch into a "network" ApiError', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
    await expect(search(req)).rejects.toMatchObject({ name: 'ApiError', status: 0, code: 'network' })
  })

  it('turns a 429 into a "rate_limited" ApiError', async () => {
    const body = JSON.stringify({ error: { code: 'rate_limited', message: 'slow down' } })
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(new Response(body, { status: 429, headers: { 'Retry-After': '15' } })),
    )
    const e: unknown = await search(req).catch((x: unknown) => x)
    expect(e).toBeInstanceOf(ApiError)
    expect(e).toMatchObject({ status: 429, code: 'rate_limited', message: 'Too many searches. Wait 15 seconds and try again.' })
  })

  /** fetch that never resolves until its signal aborts, like a hung server. */
  const hangingFetch = () =>
    vi.fn(
      (_url: string, init?: RequestInit) =>
        new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')))
        }),
    )

  it('times out a request that gets no response', async () => {
    vi.useFakeTimers()
    vi.stubGlobal('fetch', hangingFetch())
    const p = search(req).catch((x: unknown) => x)
    await vi.advanceTimersByTimeAsync(20_000)
    expect(await p).toMatchObject({ status: 0, code: 'timeout' })
  })

  it("rethrows the caller's abort unchanged", async () => {
    vi.stubGlobal('fetch', hangingFetch())
    const ctrl = new AbortController()
    const p = search(req, ctrl.signal).catch((x: unknown) => x)
    ctrl.abort()
    const e = await p
    expect(e).not.toBeInstanceOf(ApiError)
    expect((e as Error).name).toBe('AbortError')
  })
})
