import type { ScoreBreakdown } from '../../api/types'
import { percent } from '../../lib/format'

const ROWS: { key: keyof ScoreBreakdown; label: string; weight: string }[] = [
  { key: 'pitch', label: 'Pitch', weight: '×0.64' },
  { key: 'rhythm', label: 'Rhythm', weight: '×0.21' },
  { key: 'theme', label: 'Recurring theme', weight: '×0.10' },
  { key: 'topLine', label: 'Top line', weight: '×0.05' },
]

/** Overall match score with a hover/focus tooltip that breaks it down. */
export function ScoreBar({ score, breakdown }: { score: number; breakdown: ScoreBreakdown }) {
  const level = score >= 0.85 ? 'high' : score >= 0.65 ? 'mid' : 'low'
  return (
    <div className="score" tabIndex={0} aria-label={`Match ${percent(score)}`}>
      <div className="score-top">
        <span className="score-num">{percent(score)}</span>
        <span className="muted tiny-text">match</span>
      </div>
      <div className="score-track">
        <div className={`score-fill ${level}`} style={{ width: percent(score) }} />
      </div>
      <div className="tooltip" role="tooltip">
        <div className="tooltip-title">Score breakdown</div>
        {ROWS.map((r) => (
          <div key={r.key} className="tt-row">
            <span>{r.label}</span>
            <span className="tt-bar">
              <span style={{ width: percent(breakdown[r.key]) }} />
            </span>
            <span className="tt-val">{percent(breakdown[r.key])}</span>
            <span className="muted">{r.weight}</span>
          </div>
        ))}
      </div>
    </div>
  )
}
