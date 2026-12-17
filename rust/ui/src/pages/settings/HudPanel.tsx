import { useEffect, useState } from 'react'
import { Switch } from '@/components/ui/switch'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

/** Settings for the volume display, the only HUD style. */
export function HudPanel() {
  const [osd, setOsd] = useState(true)
  const [ready, setReady] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    const show = (enabled: boolean) => {
      if (cancelled) return
      setOsd(enabled)
      setReady(true)
    }
    void getConfig()
      .then((snapshot) => show(snapshot.config.hud.osd))
      .catch((e: unknown) => {
        if (!cancelled) setError(messageOf(e))
      })
    void subscribeConfigChanges((snapshot) => show(snapshot.config.hud.osd)).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const toggle = (enabled: boolean) => {
    setOsd(enabled)
    void setConfigSection('hud', { osd: enabled })
      .then(() => setError(null))
      .catch((e: unknown) => {
        setOsd(!enabled)
        setError(messageOf(e))
      })
  }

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
        <Row
          label="Show the volume display"
          action={
            <Switch
              aria-label="Show the volume display"
              checked={osd}
              disabled={!ready}
              onCheckedChange={(checked) => toggle(checked)}
              data-testid="osd-switch"
            />
          }
        >
          Turn it off if your system already shows its own.
          {error && (
            <span
              role="alert"
              data-testid="osd-save-error"
              className="block text-[var(--nf-color-feedback-danger)]"
            >
              {error}
            </span>
          )}
        </Row>
      </SettingsCard>
    </SettingsPanel>
  )
}
