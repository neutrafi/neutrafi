import type { CSSProperties } from 'react'
import { Switch } from '@/components/ui/switch'
import { useLevelDrag } from '@/hooks/useLevelDrag'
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
  /** Resolves once the level is applied, so the slider can drop its draft. */
  onDuckLevelChange: (level: number) => Promise<void>
}) {
  const { level, drag } = useLevelDrag(state.duckLevel, onDuckLevelChange)
  return (
    <div>
      <div className="flex items-start justify-between gap-3">
        <div>
          <label htmlFor="duck-other-apps" className="text-[15px] font-semibold">
            Duck other apps
          </label>
          <p className="mt-0.5 text-[12px] text-[var(--nf-color-text-secondary)]">
            When a call app such as Zoom or FaceTime talks, everything else is lowered.
          </p>
        </div>
        <Switch
          id="duck-other-apps"
          checked={state.duckingEnabled}
          disabled={disabled}
          onCheckedChange={onDuckingChange}
          aria-label="Duck other apps"
        />
      </div>
      <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex min-w-[260px] flex-1 items-center gap-3 sm:max-w-[480px]">
          <label
            htmlFor="duck-level"
            className="whitespace-nowrap text-[12px] text-[var(--nf-color-text-secondary)]"
          >
            Others hold at
          </label>
          <input
            id="duck-level"
            type="range"
            className="nf-range min-w-0 flex-1"
            min={0}
            max={100}
            step={1}
            value={level}
            disabled={disabled || !state.duckingEnabled}
            aria-label="Duck level"
            aria-valuetext={`${level} percent of their own saved level`}
            style={{ '--range-progress': `${level}%` } as CSSProperties}
            {...drag}
          />
          <span className="w-10 text-right text-[13px] font-semibold tabular-nums">{level}%</span>
        </div>
        <p className="nf-meta">
          {(state.capabilities?.maxLevel ?? 100) > 100
            ? 'App levels can boost above 100 %; ducking only lowers other apps.'
            : 'Ducking only lowers other apps; app levels apply on top of them.'}
        </p>
      </div>
    </div>
  )
}
