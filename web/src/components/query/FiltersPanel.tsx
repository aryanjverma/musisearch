import { useState } from 'react'
import type { FacetsResponse, Filters, KeySig, TimeSig } from '../../api/types'
import { activeFilterCount } from '../../lib/filters'
import { sameKey, sameTimeSig, timeSigName } from '../../lib/music'

interface Props {
  facets: FacetsResponse | null
  error: string | null
  filters: Filters
  onChange: (f: Filters) => void
}

function toggle<T>(list: T[] | undefined, item: T, eq: (a: T, b: T) => boolean): T[] {
  const cur = list ?? []
  return cur.some((x) => eq(x, item)) ? cur.filter((x) => !eq(x, item)) : [...cur, item]
}

function parseTempo(v: string): number | undefined {
  if (v.trim() === '') return undefined
  const n = Number(v)
  return Number.isFinite(n) && n > 0 ? n : undefined
}

export function FiltersPanel({ facets, error, filters, onChange }: Props) {
  const [open, setOpen] = useState(false)
  const count = activeFilterCount(filters)
  const tempoInvalid =
    filters.tempoMin !== undefined && filters.tempoMax !== undefined && filters.tempoMin > filters.tempoMax

  return (
    <section className={`panel filters ${open ? 'open' : ''}`}>
      <div className="filters-head">
        <button type="button" className="filters-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
          <span className="caret" aria-hidden="true">{open ? '▾' : '▸'}</span>
          <span className="panel-title">Filters</span>
          {count > 0 && <span className="filter-count">{count} active</span>}
        </button>
        {count > 0 && (
          <button type="button" className="link small" onClick={() => onChange({})}>
            Reset
          </button>
        )}
      </div>
      {open && (
        <div className="filters-body">
          {error && <p className="error small">Couldn’t load filter options: {error}</p>}
          {!facets && !error && <p className="muted small">Loading filter options…</p>}
          {facets && (
            <>
              <fieldset className="filter-group">
                <legend>Tempo (BPM)</legend>
                <div className="tempo-row">
                  <input
                    type="number"
                    min={1}
                    inputMode="numeric"
                    aria-label="Minimum tempo"
                    placeholder={facets.tempo ? `min ${Math.floor(facets.tempo.min)}` : 'min'}
                    value={filters.tempoMin ?? ''}
                    onChange={(e) => onChange({ ...filters, tempoMin: parseTempo(e.target.value) })}
                  />
                  <span className="muted">–</span>
                  <input
                    type="number"
                    min={1}
                    inputMode="numeric"
                    aria-label="Maximum tempo"
                    placeholder={facets.tempo ? `max ${Math.ceil(facets.tempo.max)}` : 'max'}
                    value={filters.tempoMax ?? ''}
                    onChange={(e) => onChange({ ...filters, tempoMax: parseTempo(e.target.value) })}
                  />
                </div>
                {tempoInvalid && <p className="warn small">Minimum is above maximum.</p>}
                <p className="muted tiny-text">Songs without a known tempo are hidden while a tempo filter is set.</p>
              </fieldset>

              <ChipGroup
                legend="Instruments"
                items={instrumentItems(facets.instruments ?? [])}
                isOn={(i: string) => !!filters.instruments?.includes(i)}
                onToggle={(i) => onChange({ ...filters, instruments: toggle(filters.instruments, i, (a, b) => a === b) })}
              />
              <ChipGroup
                legend="Key signature"
                items={facets.keys.map((k) => ({ value: k.key, label: k.name, count: k.count }))}
                isOn={(k: KeySig) => !!filters.keys?.some((x) => sameKey(x, k))}
                onToggle={(k) => onChange({ ...filters, keys: toggle(filters.keys, k, sameKey) })}
              />
              <ChipGroup
                legend="Time signature"
                items={facets.timeSignatures.map((t) => ({
                  value: t.timeSignature,
                  label: timeSigName(t.timeSignature),
                  count: t.count,
                }))}
                isOn={(t: TimeSig) => !!filters.timeSignatures?.some((x) => sameTimeSig(x, t))}
                onToggle={(t) => onChange({ ...filters, timeSignatures: toggle(filters.timeSignatures, t, sameTimeSig) })}
              />
              <ChipGroup
                legend="Genre"
                items={facets.genres.map((g) => ({ value: g.name, label: g.name, count: g.count }))}
                isOn={(g: string) => !!filters.genres?.some((x) => x.toLowerCase() === g.toLowerCase())}
                onToggle={(g) =>
                  onChange({ ...filters, genres: toggle(filters.genres, g, (a, b) => a.toLowerCase() === b.toLowerCase()) })
                }
              />
            </>
          )}
        </div>
      )}
    </section>
  )
}

/** "solo piano" first (the classic use), then families by count; capitalized labels. */
function instrumentItems(facet: { name: string; count: number }[]) {
  const rank = (n: string) => (n === 'solo piano' ? 0 : 1)
  return [...facet]
    .sort((a, b) => rank(a.name) - rank(b.name) || b.count - a.count)
    .map((i) => ({ value: i.name, label: i.name.charAt(0).toUpperCase() + i.name.slice(1), count: i.count }))
}

function ChipGroup<T>({
  legend,
  items,
  isOn,
  onToggle,
}: {
  legend: string
  items: { value: T; label: string; count: number }[]
  isOn: (v: T) => boolean
  onToggle: (v: T) => void
}) {
  return (
    <fieldset className="filter-group">
      <legend>{legend}</legend>
      {items.length === 0 ? (
        <p className="muted small">None in the catalog.</p>
      ) : (
        <div className="chip-row">
          {items.map((it) => (
            <button
              key={it.label}
              type="button"
              className={`fchip ${isOn(it.value) ? 'on' : ''}`}
              aria-pressed={isOn(it.value)}
              onClick={() => onToggle(it.value)}
            >
              {it.label} <span className="count">{it.count}</span>
            </button>
          ))}
        </div>
      )}
    </fieldset>
  )
}
