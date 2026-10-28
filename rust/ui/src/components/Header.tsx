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
  return (
    <header className="header">
      <div className="brand">
        <div className="mark" aria-hidden="true">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.7"
            strokeLinecap="round"
          >
            <path d="M3 12h2l2-7 3 14 3-11 2 7 2-3h4" stroke="#67d4ff" />
          </svg>
        </div>
        <div>
          <h1>
            Neutrafi <span className="brand-muted">· Global EQ</span>
          </h1>
          <div className="subtle">
            System-wide equalization · 10-band graphic · 16 parametric bands
          </div>
        </div>
      </div>
      <div className="header-actions">
        <span className={`status ${audio.running ? 'status-live' : ''}`}>
          <span className="dot" aria-hidden="true" />
          <span>
            {audio.running ? `Live · ${(audio.sampleRate / 1000).toFixed(1)} kHz` : 'Preview'}
          </span>
        </span>
        <button
          className={`btn ${audio.running ? '' : 'primary'}`}
          disabled={busy}
          onClick={onToggleAudio}
        >
          {audio.running ? 'Stop system audio' : 'Start system audio'}
        </button>
        {audio.running && (
          <button className="btn" onClick={onApplyLive} disabled={busy}>
            Apply live
          </button>
        )}
        <label className="switch">
          <input
            type="checkbox"
            checked={enabled}
            onChange={(event) => onToggleEnabled(event.target.checked)}
          />
          EQ on
        </label>
        <button className="btn ghost" onClick={onReset} disabled={busy}>
          Reset
        </button>
      </div>
    </header>
  )
}
