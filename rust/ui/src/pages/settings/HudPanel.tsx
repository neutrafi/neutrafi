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
          data-selected="true"
          className="nf-tile !rounded-[14px] px-4 py-3"
          data-testid="hud-style"
        >
          <span className="block text-[13px] font-medium">Compact bar</span>
          <span className="mt-0.5 block text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            A slim bar at the bottom of the screen. It shows for 1.5 s after the last change.
          </span>
        </div>
      </SettingsCard>
    </SettingsPanel>
  )
}
