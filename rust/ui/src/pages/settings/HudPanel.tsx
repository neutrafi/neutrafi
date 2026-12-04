import { SettingsCard, SettingsPanel } from './SettingsParts'

/** The OSD is the only HUD style. Metered was removed: no meter data reaches it. */
export function HudPanel() {
  return (
    <SettingsPanel
      id="hud"
      title="HUD"
      intro="The HUD is the small overlay that shows the output and volume when you change them."
    >
      <SettingsCard>
        <div
          className="rounded-control border border-[var(--accent-focus)] bg-[var(--nf-color-selection-bg)] px-3 py-2 text-[var(--nf-color-selection-fg)]"
          data-testid="hud-style"
        >
          <span className="block text-[13px] font-medium">Compact bar</span>
          <span className="block text-[11px] leading-4">
            A slim bar at the bottom of the screen. It shows for 1.5 s after the last change.
          </span>
        </div>
      </SettingsCard>
    </SettingsPanel>
  )
}
