import type { CSSProperties } from 'react'
import { Switch } from '@/components/ui/switch'
import type { AppsState } from '@/lib/appsApi'

export function DuckingControls({
  state,
  disabled,
  onDuckingChange,
  onDuckLevelChange,
}: {
  state: AppsState
  disabled: boolean
  onDuckingChange: (enabled: boolean) => void
  onDuckLevelChange: (level: number) => void
}) {
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      <div className="flex items-center gap-2">
        <Switch
          id="duck-other-apps"
          checked={state.duckingEnabled}
          disabled={disabled}
          onCheckedChange={onDuckingChange}
          aria-label="Duck other apps"
        />
        <label htmlFor="duck-other-apps" className="text-[11px] font-medium">
          Duck other apps
        </label>
      </div>
      <div className="flex min-w-[240px] flex-1 items-center gap-2 sm:max-w-[380px]">
        <label
          htmlFor="duck-level"
          className="whitespace-nowrap font-mono text-[9px] text-[var(--nf-color-text-tertiary)]"
        >
          others hold at
        </label>
        <input
          id="duck-level"
          type="range"
          className="nf-range min-w-0 flex-1"
          min={0}
          max={100}
          step={1}
          value={state.duckLevel}
          disabled={disabled || !state.duckingEnabled}
          aria-label="Duck level"
          aria-valuetext={`${state.duckLevel} percent of their own saved level`}
          style={{ '--range-progress': `${state.duckLevel}%` } as CSSProperties}
          onChange={(event) => onDuckLevelChange(Number(event.target.value))}
        />
        <span className="w-9 text-right font-mono text-[10px] tabular-nums">
          {state.duckLevel}%
        </span>
      </div>
      <p className="w-full font-mono text-[9px] text-[var(--nf-color-text-tertiary)] sm:w-auto">
        Others hold at this % of their own saved level. Off resets ducking immediately.
      </p>
    </div>
  )
}
