import { isBlackKey, KEYBOARD_HIGH, KEYBOARD_LOW, midiToName } from '../../lib/music'

interface Props {
  /** Keys to highlight (e.g. the selected or currently sounding note) */
  active: number[]
  onNote: (midi: number) => void
  open: boolean
  onToggle: () => void
  /** a note is selected: a key press replaces its pitch */
  replacing: boolean
}

const WHITE_KEYS: number[] = []
for (let m = KEYBOARD_LOW; m <= KEYBOARD_HIGH; m++) if (!isBlackKey(m)) WHITE_KEYS.push(m)
const BLACK_KEYS: number[] = []
for (let m = KEYBOARD_LOW; m <= KEYBOARD_HIGH; m++) if (isBlackKey(m)) BLACK_KEYS.push(m)
const WHITE_W = 100 / WHITE_KEYS.length

/** Collapsible, clickable C3–C6 keyboard: inserts at the caret (or replaces the selected note's pitch). */
export function PianoKeyboard({ active, onNote, open, onToggle, replacing: _replacing }: Props) {
  const renderKey = (m: number) => {
    const black = isBlackKey(m)
    const whiteIndex = WHITE_KEYS.findIndex((w) => w > m) // first white key to the right
    const style = black
      ? { left: `calc(${whiteIndex * WHITE_W}% - ${WHITE_W * 0.3}%)`, width: `${WHITE_W * 0.6}%` }
      : { width: `${WHITE_W}%` }
    const name = midiToName(m)
    return (
      <button
        key={m}
        type="button"
        tabIndex={-1}
        className={['piano-key', black ? 'black' : 'white', active.includes(m) ? 'active' : ''].join(' ')}
        style={style}
        title={name}
        aria-label={name}
        onPointerDown={(e) => {
          if (e.button !== 0) return
          e.preventDefault() // keep focus where it is so keyboard shortcuts keep working
          // Mouse pointerdown is activating; touch/pen must wait for pointerup (HTML user activation).
          if (e.pointerType === 'mouse') onNote(m)
        }}
        onPointerUp={(e) => {
          if (e.button !== 0) return
          if (e.pointerType !== 'mouse') {
            e.preventDefault()
            onNote(m)
          }
        }}
      >
        {!black && m % 12 === 0 && <span className="key-c">{name}</span>}
      </button>
    )
  }
  return (
    <div className="keyboard-wrap">
      <div className="keyboard-toolbar">
        <button type="button" className="filters-toggle" aria-expanded={open} onClick={onToggle} onMouseDown={(e) => e.preventDefault()}>
          <span className="caret" aria-hidden="true">{open ? '▾' : '▸'}</span>
          <span className="small">Piano keyboard</span>
        </button>
      </div>
      {open && (
        <div className="keyboard" role="group" aria-label="Piano keyboard">
          {WHITE_KEYS.map(renderKey)}
          {BLACK_KEYS.map(renderKey)}
        </div>
      )}
    </div>
  )
}
