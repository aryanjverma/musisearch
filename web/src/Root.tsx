import { lazy, Suspense } from 'react'
import App from './App'
import { useRoute } from './lib/route'

const ScorePage = lazy(() => import('./pages/ScorePage'))

/** The search app stays mounted (hidden) on a score page, so going back keeps the query and results. */
export default function Root() {
  const route = useRoute()
  const onScore = route.page === 'score'
  return (
    <>
      <div hidden={onScore}>
        <App active={!onScore} />
      </div>
      {onScore && (
        <Suspense fallback={null}>
          <ScorePage key={route.songId} songId={route.songId} />
        </Suspense>
      )}
    </>
  )
}
