import { formatDb } from '../lib/eq'

interface PreampPanelProps {
  preampDb: number
  suggestedDb: number
  onChange: (value: number) => void
  onAuto: () => void
}

export function PreampPanel({ preampDb, suggestedDb, onChange, onAuto }: PreampPanelProps) {
  const suggestion =
    suggestedDb < -0.05
      ? `Suggested: ${formatDb(suggestedDb)} dB`
      : 'No headroom correction needed.'
  return (
    <section className="card">
      <div className="card-head">
        <h2>Preamp</h2>
        <span className="meta">before filters</span>
      </div>
      <div className="preamp-row">
        <input
          type="range"
          min={-24}
          max={24}
          step={0.1}
          value={preampDb}
          aria-label="Preamp"
          onChange={(event) => onChange(Number(event.target.value))}
        />
        <input
          className="num"
          type="number"
          min={-24}
          max={24}
          step={0.1}
          value={formatDb(preampDb)}
          aria-label="Preamp dB"
          onChange={(event) => onChange(Number(event.target.value))}
        />
        <button className="btn" onClick={onAuto} title="Set preamp to cancel the largest boost">
          Auto
        </button>
      </div>
      <div className="preamp-hint">
        A negative preamp buys headroom for boosts. <span>{suggestion}</span>
      </div>
    </section>
  )
}
