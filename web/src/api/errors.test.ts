import { describe, expect, it } from 'vitest'
import {
  ApiError,
  apiErrorFromResponse,
  errorMessage,
  isLocalApiBase,
  networkError,
  parseRetryAfter,
  rateLimitMessage,
  timeoutError,
} from './errors'

describe('isLocalApiBase', () => {
  it('recognises this machine', () => {
    expect(isLocalApiBase('http://localhost:8080')).toBe(true)
    expect(isLocalApiBase('http://127.0.0.1:8080')).toBe(true)
    expect(isLocalApiBase('http://[::1]:8080')).toBe(true)
    expect(isLocalApiBase('http://api.localhost')).toBe(true)
  })
  it('treats anything else as remote', () => {
    expect(isLocalApiBase('https://api.example.com')).toBe(false)
    expect(isLocalApiBase('https://localhost.example.com')).toBe(false)
    expect(isLocalApiBase('not a url')).toBe(false)
  })
})

describe('networkError', () => {
  it('suggests starting the server in local development', () => {
    const e = networkError('http://localhost:8080')
    expect(e).toMatchObject({ status: 0, code: 'network' })
    expect(e.message).toBe("Can't reach the musisearch server at http://localhost:8080. Is it running?")
  })
  it('gives a friendly message without setup hints or the URL in production', () => {
    const e = networkError('https://api.example.com')
    expect(e).toMatchObject({ status: 0, code: 'network' })
    expect(e.message).toBe('The search server is unavailable right now. Try again in a minute.')
    expect(e.message).not.toMatch(/running|example\.com/)
  })
})

describe('timeoutError', () => {
  it('is a status-0 "timeout" ApiError', () => {
    expect(timeoutError()).toMatchObject({ status: 0, code: 'timeout' })
    expect(timeoutError().message).toMatch(/taking too long/)
  })
})

describe('rate limiting (429)', () => {
  it('parses delta-seconds Retry-After only', () => {
    expect(parseRetryAfter('5')).toBe(5)
    expect(parseRetryAfter(' 30 ')).toBe(30)
    expect(parseRetryAfter(null)).toBeNull()
    expect(parseRetryAfter('')).toBeNull()
    expect(parseRetryAfter('Wed, 21 Oct 2026 07:28:00 GMT')).toBeNull()
    expect(parseRetryAfter('1.5')).toBeNull()
  })

  it('mentions the wait only when it is a useful number of seconds', () => {
    expect(rateLimitMessage(null)).toBe('Too many searches. Wait a moment and try again.')
    expect(rateLimitMessage(1)).toBe('Too many searches. Wait a moment and try again.')
    expect(rateLimitMessage(10)).toBe('Too many searches. Wait 10 seconds and try again.')
    expect(rateLimitMessage(3600)).toBe('Too many searches. Wait a moment and try again.')
  })

  it('maps a 429 JSON error body to a rate_limited ApiError with our message', () => {
    const body = JSON.stringify({ error: { code: 'rate_limited', message: 'rate limit exceeded: 30/min per ip' } })
    const e = apiErrorFromResponse(429, 'Too Many Requests', body)
    expect(e).toBeInstanceOf(ApiError)
    expect(e).toMatchObject({ status: 429, code: 'rate_limited' })
    expect(errorMessage(e)).toBe('Too many searches. Wait a moment and try again.')
  })

  it('handles a 429 without a JSON body, using Retry-After', () => {
    const e = apiErrorFromResponse(429, 'Too Many Requests', 'slow down', '20')
    expect(e).toMatchObject({ status: 429, code: 'rate_limited' })
    expect(e.message).toBe('Too many searches. Wait 20 seconds and try again.')
  })
})

describe('apiErrorFromResponse', () => {
  it('uses the code and message from the §4 error body', () => {
    const body = JSON.stringify({ error: { code: 'query_too_short', message: 'query needs at least 4 notes, got 2' } })
    const e = apiErrorFromResponse(400, 'Bad Request', body)
    expect(e).toMatchObject({ status: 400, code: 'query_too_short', message: 'query needs at least 4 notes, got 2' })
    expect(errorMessage(e)).toBe('Query too short: query needs at least 4 notes, got 2')
  })

  it('keeps the server message for a JSON 503', () => {
    const body = JSON.stringify({ error: { code: 'internal', message: 'index is loading' } })
    expect(apiErrorFromResponse(503, 'Service Unavailable', body)).toMatchObject({ code: 'internal', message: 'index is loading' })
  })

  it('treats a non-JSON 502/503/504 (proxy or host error page) as unavailable', () => {
    for (const status of [502, 503, 504]) {
      const e = apiErrorFromResponse(status, 'Bad Gateway', '<html><body>error code: 502</body></html>')
      expect(e).toMatchObject({ status, code: 'unavailable' })
      expect(e.message).toBe('The search server is unavailable right now. Try again in a minute.')
    }
  })

  it('falls back to status-derived codes for other non-JSON errors', () => {
    expect(apiErrorFromResponse(404, 'Not Found', '')).toMatchObject({ code: 'not_found', message: '404 Not Found' })
    expect(apiErrorFromResponse(500, 'Internal Server Error', 'boom')).toMatchObject({ code: 'internal', message: 'boom' })
    expect(apiErrorFromResponse(400, 'Bad Request', '{"oops":1}')).toMatchObject({ code: 'bad_request' })
  })
})

describe('errorMessage', () => {
  it('handles non-ApiError values', () => {
    expect(errorMessage(new Error('x'))).toBe('x')
    expect(errorMessage('plain')).toBe('plain')
  })
})
