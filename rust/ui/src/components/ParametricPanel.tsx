import { formatDb } from '../lib/eq'
import {
  CHANNELS,
  FILTER_TYPES,
  type Channel,
  type FilterKind,
  type ParametricBand,
} from '../types'

interface ParametricPanelProps {
  bands: ParametricBand[]
  onChange: (index: number, patch: Partial<ParametricBand>) => void
  onAdd: () => void
  onRemove: (index: number) => void
}

export function ParametricPanel({ bands, onChange, onAdd, onRemove }: ParametricPanelProps) {
  return (
    <section className="card">
      <div className="card-head">
        <h2>Parametric</h2>
        <span className="meta">{bands.length}/16</span>
      </div>
      <div className="param-head">
        <span />
        <span>type</span>
        <span>freq</span>
        <span>gain</span>
        <span>Q</span>
        <span>ch</span>
        <span />
      </div>
      <div className="param-list">
        {bands.length === 0 ? (
          <div className="empty">
            No parametric bands. Add one, or import an Equalizer APO config.
          </div>
        ) : (
          bands.map((band, index) => {
            const usesGain =
              FILTER_TYPES.find((item) => item.value === band.kind)?.usesGain ?? false
            return (
              <div
                className={`param-row ${band.enabled ? '' : 'off'}`}
                key={`${index}-${band.kind}`}
              >
                <input
                  type="checkbox"
                  checked={band.enabled}
                  aria-label={`Enable band ${index + 1}`}
                  onChange={(event) => onChange(index, { enabled: event.target.checked })}
                />
                <select
                  aria-label={`Band ${index + 1} type`}
                  value={band.kind}
                  onChange={(event) => onChange(index, { kind: event.target.value as FilterKind })}
                >
                  {FILTER_TYPES.map((item) => (
                    <option key={item.value} value={item.value}>
                      {item.label}
                    </option>
                  ))}
                </select>
                <input
                  type="number"
                  min={1}
                  max={24000}
                  step={1}
                  value={Math.round(band.frequencyHz)}
                  aria-label={`Band ${index + 1} frequency`}
                  onChange={(event) => onChange(index, { frequencyHz: Number(event.target.value) })}
                />
                <input
                  type="number"
                  min={-24}
                  max={24}
                  step={0.1}
                  value={formatDb(band.gainDb)}
                  disabled={!usesGain}
                  aria-label={`Band ${index + 1} gain`}
                  onChange={(event) => onChange(index, { gainDb: Number(event.target.value) })}
                />
                <input
                  type="number"
                  min={0.1}
                  max={18}
                  step={0.01}
                  value={Number(band.q.toFixed(2))}
                  aria-label={`Band ${index + 1} Q`}
                  onChange={(event) => onChange(index, { q: Number(event.target.value) })}
                />
                <select
                  aria-label={`Band ${index + 1} channel`}
                  value={band.channel}
                  onChange={(event) => onChange(index, { channel: event.target.value as Channel })}
                >
                  {CHANNELS.map((item) => (
                    <option key={item.value} value={item.value}>
                      {item.label}
                    </option>
                  ))}
                </select>
                <button
                  className="x"
                  aria-label={`Remove band ${index + 1}`}
                  onClick={() => onRemove(index)}
                >
                  ×
                </button>
              </div>
            )
          })
        )}
      </div>
      <button className="btn add-band" onClick={onAdd} disabled={bands.length >= 16}>
        + Add band
      </button>
    </section>
  )
}
