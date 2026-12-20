import type { Filters } from '../api/types'

export function activeFilterCount(f: Filters): number {
  return (
    (f.tempoMin !== undefined || f.tempoMax !== undefined ? 1 : 0) +
    (f.keys?.length ?? 0) +
    (f.timeSignatures?.length ?? 0) +
    (f.genres?.length ?? 0) +
    (f.instruments?.length ?? 0)
  )
}

/** Drop empty arrays/undefined so the request body only carries filters that are set. */
export function cleanFilters(f: Filters): Filters | undefined {
  const out: Filters = {}
  if (f.tempoMin !== undefined) out.tempoMin = f.tempoMin
  if (f.tempoMax !== undefined) out.tempoMax = f.tempoMax
  if (f.keys?.length) out.keys = f.keys
  if (f.timeSignatures?.length) out.timeSignatures = f.timeSignatures
  if (f.genres?.length) out.genres = f.genres
  if (f.instruments?.length) out.instruments = f.instruments
  return Object.keys(out).length ? out : undefined
}
