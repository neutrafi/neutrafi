import { useState } from 'react'
import { VolumeKeysAccess } from '@/components/VolumeKeysAccess'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { useMediaKeysStatus } from '@/hooks/useMediaKeysStatus'
import {
  requestVolumeKeys,
  setMediaKeysEnabled,
  VOLUME_KEYS_PERMISSION,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { Row, messageOf } from './SettingsParts'

function volumeKeysText(status: MediaKeysStatus): string {
  if (!status.enabled) return 'Off. The volume keys use the system volume and display.'
  if (status.active) return 'On. The volume keys change Neutrafi’s volume and show its display.'
  if (!status.trusted)
    return `On, but macOS needs you to allow it in ${VOLUME_KEYS_PERMISSION[status.permission]}. The keys start working as soon as you do.`
  return 'Allowed, but the volume keys do not reach Neutrafi yet. It keeps trying. If this stays, quit Neutrafi and open it again.'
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

  const run = async (change: () => Promise<MediaKeysStatus>) => {
    setBusy(true)
    try {
      setStatus(await change())
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  const needsAccess = status?.platform === 'macos' && status.enabled && !status.trusted
  const shownError = error ?? loadError

  return (
    <Row
      label="Volume keys"
      action={
        <>
          {needsAccess && (
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => void run(requestVolumeKeys)}
              data-testid="volume-keys-allow"
            >
              Allow
            </Button>
          )}
          <Switch
            aria-label="Handle volume keys in Neutrafi"
            checked={status?.enabled ?? false}
            disabled={!status || busy}
            onCheckedChange={(checked) => void run(() => setMediaKeysEnabled(checked))}
            data-testid="volume-keys-switch"
          />
        </>
      }
    >
      <span data-testid="volume-keys-status">{status ? volumeKeysText(status) : 'Checking…'}</span>
      {needsAccess && <VolumeKeysAccess permission={status.permission} />}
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
