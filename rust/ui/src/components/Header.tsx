import type { AudioStatus } from '../types'

interface HeaderProps {
  audio: AudioStatus
  enabled: boolean
  busy: boolean
  onToggleEnabled: (enabled: boolean) => void
  onToggleAudio: () => void
  onApplyLive: () => void
  onReset: () => void
}

export function Header({
  audio,
  enabled,
  busy,
  onToggleEnabled,
  onToggleAudio,
  onApplyLive,
  onReset,
}: HeaderProps) {
  const rate =
    audio.sampleRate > 0 ? `${(audio.sampleRate / 1000).toFixed(1)} kHz` : 'No system tap'

  return (
    <header className="masthead">
      <div className="brand-block">
        <div className="monogram" aria-hidden="true">
          <span>OV</span>
          <i />
        </div>
        <div className="brand-copy">
          <div className="eyebrow">Neutrafi Audio / System Tools</div>
          <h1>Neutrafi</h1>
          <div className="brand-sub">
            Global Equalizer <span>·</span> 10-band graphic <span>/</span> 16 parametric
          </div>
        </div>
      </div>

      <div className="masthead-controls">
        <div
          className={`session ${audio.running ? 'session-live' : ''}`}
          data-testid="audio-status"
        >
          <span className="led" aria-hidden="true" />
          <div>
            <div className="session-label">{audio.running ? `Live · ${rate}` : 'Preview'}</div>
            <div className="session-meta">{audio.running ? 'SYSTEM TAP ENGAGED' : rate}</div>
          </div>
        </div>

        <button
          className={`btn ${audio.running ? 'btn-quiet' : 'btn-brass'}`}
          data-testid="audio-toggle"
          disabled={busy}
          onClick={onToggleAudio}
        >
          {audio.running ? 'Stop system audio' : 'Start system audio'}
        </button>

        {audio.running && (
          <button className="btn btn-quiet" onClick={onApplyLive} disabled={busy}>
            Apply live
          </button>
        )}

        <label className="power-switch">
          <input
            type="checkbox"
            checked={enabled}
            onChange={(event) => onToggleEnabled(event.target.checked)}
          />
          <span className="power-track" aria-hidden="true">
            <span />
          </span>
          <span className="power-label">EQ on</span>
        </label>

        <button className="btn btn-ghost" onClick={onReset} disabled={busy}>
          Reset
        </button>
      </div>
    </header>
  )
}
