import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { useMediaKeysStatus } from '@/hooks/useMediaKeysStatus'
import { hostOpenSystemSettings } from '@/lib/hostApi'
import { setMediaKeysEnabled, type MediaKeysStatus } from '@/lib/volumeApi'
import { Row, messageOf } from './SettingsParts'

function volumeKeysText(status: MediaKeysStatus): string {
  if (!status.enabled) return 'Off. The volume keys use the system volume and display.'
  if (status.active) return 'On. The volume keys change Neutrafi’s volume and show its display.'
  if (!status.trusted)
    return 'Needs Accessibility access: allow Neutrafi in Privacy & Security › Accessibility. After an update, Neutrafi may already be listed and on: switch it off and on again. It starts working as soon as you do.'
  return 'Access is granted but the key tap is not running yet. Neutrafi retries automatically. If this stays, switch Neutrafi off and on again in the Accessibility list.'
}

/** Settings › General: let Neutrafi handle the keyboard volume keys. */
export function VolumeKeysRow() {
  const { status, error: loadError, setStatus } = useMediaKeysStatus()
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  if (status?.platform === 'linux') {
    return (
      <Row label="Volume keys">
        Linux has no system-wide way to capture the volume keys, so they keep using the system
        volume.
      </Row>
    )
  }

  const toggle = async (enabled: boolean) => {
    setBusy(true)
    try {
      setStatus(await setMediaKeysEnabled(enabled))
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  const openAccessibility = async () => {
    try {
      await hostOpenSystemSettings('accessibility')
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  const shownError = error ?? loadError

  return (
    <Row
      label="Volume keys"
      action={
        <>
          {status?.platform === 'macos' && status.enabled && !status.trusted && (
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void openAccessibility()}
              data-testid="open-accessibility"
            >
              Open Accessibility settings
            </Button>
          )}
          <Switch
            aria-label="Handle volume keys in Neutrafi"
            checked={status?.enabled ?? false}
            disabled={!status || busy}
            onCheckedChange={(checked) => void toggle(checked)}
            data-testid="volume-keys-switch"
          />
        </>
      }
    >
      <span data-testid="volume-keys-status">{status ? volumeKeysText(status) : 'Checking…'}</span>
      {status?.platform === 'windows' && (
        <span className="block">
          Neutrafi watches the volume keys with a keyboard hook and reads no other keys.
        </span>
      )}
      {shownError && (
        <span role="alert" className="block text-[var(--nf-color-feedback-danger)]">
          {shownError}
        </span>
      )}
    </Row>
  )
}
