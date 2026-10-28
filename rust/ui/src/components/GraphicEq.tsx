import { formatDb, formatHz } from '../lib/eq'
import { GRAPHIC_FREQUENCIES, type GraphicEq as GraphicEqState } from '../types'

interface GraphicEqProps {
  settings: GraphicEqState
  enabled: boolean
  onChange: (index: number, gainDb: number) => void
}

export function GraphicEq({ settings, enabled, onChange }: GraphicEqProps) {
  return (
    <section className="card">
      <div className="card-head">
        <h2>Graphic EQ</h2>
        <span className="meta">ISO 1/3 octave · ±12 dB</span>
      </div>
      <div className="fader-stage">
        <div className="fader-axis" aria-hidden="true">
          <span>+12</span>
          <span>0</span>
          <span>−12</span>
        </div>
        <div className="bands">
          {GRAPHIC_FREQUENCIES.map((frequency, index) => {
            const value = settings.bandsDb[index] ?? 0
            return (
              <div className="band" key={frequency}>
                <div className="val" data-testid={`graphic-value-${index}`}>
                  {formatDb(value)}
                </div>
                <div className="slider-wrap">
                  <input
                    className="vertical"
                    type="range"
                    min={-12}
                    max={12}
                    step={0.1}
                    value={value}
                    disabled={!enabled}
                    aria-label={`${formatHz(frequency)} Hz gain`}
                    onChange={(event) => onChange(index, Number(event.target.value))}
                  />
                </div>
                <div className="hz">{formatHz(frequency)}</div>
              </div>
            )
          })}
        </div>
      </div>
      <div className="graphic-foot">
        <span>ISO 1/3 octave · Q 1.0</span>
        <span>Cut / boost ±12 dB</span>
      </div>
    </section>
  )
}
