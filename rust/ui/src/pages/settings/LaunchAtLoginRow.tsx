import { useCallback, useEffect, useState } from 'react'
import { Switch } from '@/components/ui/switch'
import {
  getLaunchAtLoginStatus,
  setLaunchAtLogin,
  subscribeLaunchAtLoginChanges,
  type LaunchAtLoginStatus,
} from '@/lib/launchAtLoginApi'
import { subscribeConfigChanges } from '@/lib/configApi'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { Row, messageOf } from './SettingsParts'

/** Settings › General: start hidden in the menu bar or tray when the user logs in. */
export function LaunchAtLoginRow() {
  const [status, setStatus] = useState<LaunchAtLoginStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const host = useHostPermissions()

  const refresh = useCallback(async () => {
    try {
      const next = await getLaunchAtLoginStatus()
      setStatus(next)
      setError(next.error)
    } catch (caught: unknown) {
      setError(messageOf(caught))
    }
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    void getLaunchAtLoginStatus()
      .then((next) => {
        if (cancelled) return
        setStatus(next)
        setError(next.error)
      })
      .catch((caught: unknown) => {
        if (!cancelled) setError(messageOf(caught))
      })
    void subscribeLaunchAtLoginChanges((next) => {
      if (cancelled) return
      setStatus(next)
      setError(next.error)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    let unlistenConfig: (() => void) | null = null
    void subscribeConfigChanges(() => {
      if (!cancelled) void refresh()
    }).then((off) => {
      if (cancelled) off()
      else unlistenConfig = off
    })
    return () => {
      cancelled = true
      unlisten?.()
      unlistenConfig?.()
    }
  }, [refresh])

  const toggle = async (enabled: boolean) => {
    setBusy(true)
    try {
      const next = await setLaunchAtLogin(enabled)
      setStatus(next)
      setError(next.error)
    } catch (caught: unknown) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Row
      label="Open at login"
      action={
        <Switch
          aria-label="Open at login"
          checked={status?.value ?? false}
          disabled={!status || busy}
          onCheckedChange={(checked) => void toggle(checked)}
          data-testid="launch-at-login-switch"
        />
      }
    >
      <span>Starts hidden in the {host?.platform === 'macos' ? 'menu bar' : 'tray'}.</span>
      {host?.platform === 'macos' && (
        <span className="block">
          macOS may show a “Background item added” notice. You can manage it in System Settings ›
          General › Login Items.
        </span>
      )}
      {error && (
        <span
          role="alert"
          data-testid="launch-at-login-error"
          className="block text-[var(--nf-color-feedback-danger)]"
        >
          {error}
        </span>
      )}
    </Row>
  )
}
