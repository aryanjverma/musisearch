import type { Mode, SearchResult } from '../../api/types'
import type { Playback } from '../../hooks/usePlayback'
import { lineLabel, measureRange, songMetaBits, transpositionLabel } from '../../lib/format'
import { PianoRollExcerpt } from './PianoRoll'
import { ScoreBar } from './ScoreBar'
import { ScoreExcerpt } from './ScoreExcerpt'
import { ThemeBadge } from './ThemeBadge'

interface Props {
  result: SearchResult
  mode: Mode
  queryNoteCount: number
  playback: Playback
}

export function ResultCard({ result, mode, queryNoteCount, playback }: Props) {
  const { song, line, span } = result
  const playId = `result-${result.rank}-${song.id}-${line.lineId}-${span.startMeasure}`
  const playing = playback.playingId === playId
  const aligned = result.matchedNotes.filter((n) => n.queryIndex !== null).length

  const onPlay = () => {
    if (playing) playback.stop()
    else
      void playback.play(
        playId,
        result.matchedNotes.map((n) => ({ midi: n.midi, time: n.onset, duration: n.duration })),
      )
  }

  return (
    <article className="card result">
      <header className="result-head">
        <span className="rank" aria-label={`Rank ${result.rank}`}>
          {result.rank}
        </span>
        <div className="result-title">
          <h3>{song.title}</h3>
          <div className="muted small">
            {song.composer ?? 'Unknown composer'}
            {songMetaBits(song).map((b) => (
              <span key={b}> · {b}</span>
            ))}
          </div>
        </div>
        <ScoreBar score={result.score} breakdown={result.scoreBreakdown} />
      </header>

      <div className="result-tags">
        <span className="tag strong">{measureRange(span)}</span>
        <span className="tag">{lineLabel(line)}</span>
        {(mode === 'any' || result.transposition !== 0) && (
          <span className={`tag ${result.transposition !== 0 ? 'accent' : ''}`} title="Score pitch = your pitch + transposition">
            {transpositionLabel(result.transposition)}
          </span>
        )}
        {result.themeId !== null && <ThemeBadge themeId={result.themeId} />}
        {song.genres.map((g) => (
          <span key={g} className="tag genre">
            {g}
          </span>
        ))}
        <span className="tag subtle">{song.format === 'musicxml' ? 'MusicXML' : 'MIDI'}</span>
      </div>

      {song.format === 'musicxml' ? (
        <ScoreExcerpt result={result} fallback={<PianoRollExcerpt result={result} />} />
      ) : (
        <PianoRollExcerpt result={result} />
      )}

      <footer className="result-foot">
        <button type="button" className="btn small" onClick={onPlay}>
          {playing ? '■ Stop' : '▶ Play matched notes'}
        </button>
        <span className="muted tiny-text">
          {aligned}/{queryNoteCount} query notes aligned
          {!isHashName(song.fileName) && <> · {song.fileName}</>}
        </span>
      </footer>
    </article>
  )
}

/** PDMX stores files under content hashes (e.g. "QmUAka…7ii.mxl"); those names mean nothing to users. */
function isHashName(name: string): boolean {
  return /^Qm[1-9A-HJ-NP-Za-km-z]{40,}\.\w+$/.test(name)
}
