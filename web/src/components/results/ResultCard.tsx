import type { Mode, SearchResult } from '../../api/types'
import type { Playback } from '../../hooks/usePlayback'
import { instrumentLabel, lineLabel, measureRange, songMetaBits, transpositionLabel } from '../../lib/format'
import { PianoRollExcerpt } from './PianoRoll'
import { ScoreBar } from './ScoreBar'
import { ScoreExcerpt } from './ScoreExcerpt'
import { ThemeBadge } from './ThemeBadge'
import { onLinkClick, scorePath } from '../../lib/route'

interface Props {
  result: SearchResult
  mode: Mode
  queryNoteCount: number
  playback: Playback
}

export function ResultCard({ result, mode, playback }: Props) {
  const { song, line, span } = result
  const playId = `result-${result.rank}-${song.id}-${line.lineId}-${span.startMeasure}`
  const playing = playback.playingId === playId

  const onPlay = () => {
    if (playing) playback.stop()
    else
      void playback.play(
        playId,
        result.matchedNotes.map((n) => ({ midi: n.midi, time: n.onset, duration: n.duration })),
      )
  }

  const metaBits = songMetaBits(song)
  const showTransposition = mode === 'any' || result.transposition !== 0

  return (
    <article className="result">
      <header className="result-head">
        <span className="rank" aria-label={`Rank ${result.rank}`}>
          {result.rank}.
        </span>
        <div className="result-title">
          <h3>{song.title}</h3>
          <div className="result-meta">
            {song.composer ?? 'Unknown composer'}
            {metaBits.length > 0 && <> · {metaBits.join(' · ')}</>}
          </div>
        </div>
        <ScoreBar score={result.score} breakdown={result.scoreBreakdown} />
      </header>

      <div className="result-detail">
        <span>{measureRange(span)}</span>
        <span className="sep">{lineLabel(line)}</span>
        {showTransposition && <span className="sep">{transpositionLabel(result.transposition)}</span>}
        {result.themeId !== null && (
          <>
            <span className="sep">
              <ThemeBadge themeId={result.themeId} />
            </span>
          </>
        )}
        {result.matchCount > 1 && (
          <span className="sep repeat-count" title={`Also at ${result.repeats.map((r) => measureRange(r.span)).join(', ')}`}>
            {result.matchCount} matches in this song (also {result.repeats.slice(0, 3).map((r) => measureRange(r.span)).join(', ')}
            {result.repeats.length > 3 ? `, +${result.repeats.length - 3} more` : ''})
          </span>
        )}
        {instrumentLabel(song.instruments) && <span className="sep">{instrumentLabel(song.instruments)}</span>}
        {song.genres.length > 0 && <span className="sep">{song.genres.join(', ')}</span>}
        <span className="sep">{song.format === 'musicxml' ? 'MusicXML' : 'MIDI'}</span>
      </div>

      {song.format === 'musicxml' ? (
        <ScoreExcerpt result={result} fallback={<PianoRollExcerpt result={result} />} />
      ) : (
        <PianoRollExcerpt result={result} />
      )}

      <footer className="result-foot">
        <button type="button" className="btn text small" onClick={onPlay}>
          {playing ? 'Stop' : 'Play'}
        </button>
        <a className="btn text small" href={scorePath(song)} onClick={onLinkClick}>
          View full score
        </a>
      </footer>
    </article>
  )
}