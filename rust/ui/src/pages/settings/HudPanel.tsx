import { useState } from 'react'
import { readHudStyle, writeHudStyle, type HudStyle } from '@/lib/uiPrefs'
import { SettingsCard, SettingsPanel } from './SettingsParts'

const OPTIONS: ReadonlyArray<{ id: HudStyle; label: string; hint: string }> = [
  {
    id: 'compact',
    label: 'Compact bar',
    hint: 'A slim bar with the volume and the correction state. The default.',
  },
  {
    id: 'metered',
    label: 'Metered mini-card',
    hint: 'A small card that adds level meters. Opt in.',
  },
]

export function HudPanel() {
  const [style, setStyle] = useState<HudStyle>(readHudStyle)
  const choose = (next: HudStyle) => {
    setStyle(next)
    writeHudStyle(next)
  }
  return (
    <SettingsPanel
      id="hud"
      title="HUD"
      intro="The HUD is the small overlay that shows volume and correction state when you change them."
    >
      <SettingsCard>
        <p
          className="mb-3 rounded-control border border-[var(--nf-color-border-default)] px-3 py-2 text-[12px]"
          data-testid="hud-availability"
        >
          The HUD overlay is not available in this version yet. Your choice below is saved and will
          be used when it arrives.
        </p>
        <div role="radiogroup" aria-label="HUD style" className="flex flex-col gap-1.5">
          {OPTIONS.map((option) => (
            <button
              key={option.id}
              type="button"
              role="radio"
              aria-checked={style === option.id}
              onClick={() => choose(option.id)}
              className={
                style === option.id
                  ? 'rounded-control border border-[var(--accent-focus)] bg-[var(--nf-color-selection-bg)] px-3 py-2 text-left text-[var(--nf-color-selection-fg)]'
                  : 'rounded-control border border-[var(--nf-color-border-default)] px-3 py-2 text-left hover:bg-[var(--nf-color-action-ghost-bg-hover)]'
              }
            >
              <span className="block text-[13px] font-medium">{option.label}</span>
              <span className="block text-[11px] leading-4">{option.hint}</span>
            </button>
          ))}
        </div>
      </SettingsCard>
    </SettingsPanel>
  )
}
