import { useEffect, useRef, useState } from 'react'

/** Becomes true the first time the element scrolls near the viewport, and stays true. */
export function useInView<T extends Element>(rootMargin = '200px') {
  const ref = useRef<T | null>(null)
  // Without IntersectionObserver (old browsers, tests) everything counts as visible.
  const [inView, setInView] = useState(() => typeof IntersectionObserver === 'undefined')

  useEffect(() => {
    const el = ref.current
    if (!el || inView) return
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setInView(true)
          obs.disconnect()
        }
      },
      { rootMargin },
    )
    obs.observe(el)
    return () => obs.disconnect()
  }, [inView, rootMargin])

  return { ref, inView }
}
