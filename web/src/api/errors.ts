// Error type and user-facing messages for the API client. Kept free of import.meta.env so it can be
// unit-tested with any API base.

import type { ApiErrorBody } from './types'

/**
 * An error from the API (status + code from the §4 error body), or a client-side failure with status 0:
 * "network" (server unreachable) or "timeout" (no response in time).
 */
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

/** True when the API base points at this machine (local development), where setup hints make sense. */
export function isLocalApiBase(base: string): boolean {
  let host: string
  try {
    host = new URL(base).hostname
  } catch {
    return false
  }
  return host === 'localhost' || host === '[::1]' || host.endsWith('.localhost') || /^127\./.test(host)
}

const UNAVAILABLE = 'The search server is unavailable right now. Try again in a minute.'

export function networkError(base: string): ApiError {
  const message = isLocalApiBase(base) ? `Can't reach the musisearch server at ${base}. Is it running?` : UNAVAILABLE
  return new ApiError(0, 'network', message)
}

export function timeoutError(): ApiError {
  return new ApiError(0, 'timeout', 'The search server is taking too long to respond. Try again in a minute.')
}

/** Seconds from a Retry-After header (delta-seconds form only), or null. */
export function parseRetryAfter(value: string | null | undefined): number | null {
  if (!value || !/^\s*\d+\s*$/.test(value)) return null
  return Number(value)
}

export function rateLimitMessage(retryAfterSec: number | null): string {
  if (retryAfterSec !== null && retryAfterSec > 1 && retryAfterSec <= 120)
    return `Too many searches. Wait ${retryAfterSec} seconds and try again.`
  return 'Too many searches. Wait a moment and try again.'
}

function isErrorBody(x: unknown): x is ApiErrorBody {
  if (typeof x !== 'object' || x === null) return false
  const e = (x as { error?: unknown }).error
  return typeof e === 'object' && e !== null && typeof (e as { message?: unknown }).message === 'string'
}

/** Build an ApiError from a non-2xx response's status, body text and Retry-After header. */
export function apiErrorFromResponse(
  status: number,
  statusText: string,
  text: string,
  retryAfter: string | null = null,
): ApiError {
  if (status === 429) return new ApiError(429, 'rate_limited', rateLimitMessage(parseRetryAfter(retryAfter)))
  let body: unknown = null
  try {
    body = JSON.parse(text)
  } catch {
    // not JSON
  }
  if (isErrorBody(body)) return new ApiError(status, body.error.code, body.error.message)
  // A non-JSON 502/503/504 comes from a proxy or host in front of the server, not the server itself.
  if (status === 502 || status === 503 || status === 504) return new ApiError(status, 'unavailable', UNAVAILABLE)
  const code = status === 404 ? 'not_found' : status >= 500 ? 'internal' : 'bad_request'
  return new ApiError(status, code, text.trim() || `${status} ${statusText}`)
}

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === 'query_too_short') return `Query too short: ${e.message}`
    return e.message
  }
  if (e instanceof Error) return e.message
  return String(e)
}
