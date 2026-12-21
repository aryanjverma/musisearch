// Minimal client-side routing: "/" is the search app, "/score/<song-name>/<song-id>" a song's full score.
import { useEffect, useState } from 'react'

export type Route = { page: 'search' } | { page: 'score'; songId: string }

/** "Ode to Joy (Beethoven)" -> "ode-to-joy-beethoven". Cosmetic: the song id identifies the song. */
export function slugify(title: string): string {
  const s = title
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 80)
    .replace(/-+$/, '')
  return s || 'score'
}

export function scorePath(song: { id: string; title: string }): string {
  return `/score/${slugify(song.title)}/${encodeURIComponent(song.id)}`
}

export function parseRoute(pathname: string): Route {
  const m = /^\/score\/(?:[^/]+\/)?([^/]+)\/?$/.exec(pathname)
  if (m) {
    try {
      return { page: 'score', songId: decodeURIComponent(m[1]) }
    } catch {
      return { page: 'search' }
    }
  }
  return { page: 'search' }
}

const ROUTE_EVENT = 'musisearch:navigate'

/** True after an in-app navigation, so "back" can return to the search page with its state. */
let navigatedInApp = false

export function navigate(path: string, { replace = false } = {}) {
  if (replace) window.history.replaceState(null, '', path)
  else {
    window.history.pushState(null, '', path)
    navigatedInApp = true
  }
  window.dispatchEvent(new Event(ROUTE_EVENT))
}

/** Back to the search page: history back if we came from it (keeps scroll), else a fresh navigation. */
export function backToSearch() {
  if (navigatedInApp) window.history.back()
  else navigate('/')
}

/** Left-clicks on an in-app link navigate without a page load; modified clicks open a new tab as usual. */
export function onLinkClick(e: React.MouseEvent<HTMLAnchorElement>) {
  if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
  e.preventDefault()
  navigate(e.currentTarget.getAttribute('href') ?? '/')
}

export function useRoute(): Route {
  const [route, setRoute] = useState(() => parseRoute(window.location.pathname))
  useEffect(() => {
    const update = () => setRoute(parseRoute(window.location.pathname))
    window.addEventListener('popstate', update)
    window.addEventListener(ROUTE_EVENT, update)
    return () => {
      window.removeEventListener('popstate', update)
      window.removeEventListener(ROUTE_EVENT, update)
    }
  }, [])
  return route
}
