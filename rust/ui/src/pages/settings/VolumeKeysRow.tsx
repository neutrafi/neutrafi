import { useState } from 'react'
import { VolumeKeysAccess } from '@/components/VolumeKeysAccess'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { useMediaKeysStatus } from '@/hooks/useMediaKeysStatus'
import {
  requestVolumeKeys,
  setMediaKeysEnabled,
  setMediaKeysTakeOver,
  VOLUME_KEYS_PERMISSION,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { Row, messageOf } from './SettingsParts'

const SHARED =
  'macOS changes the volume of outputs that have their own, and Neutrafi the volume of all others.'

function volumeKeysText(status: MediaKeysStatus): string {
  if (!status.enabled) return 'Off. The volume keys use the system volume and display.'
  if (status.active && status.takeOver && status.trusted)
    return 'On. The volume keys change Neutrafi’s volume and show its display.'
  if (status.active) return `On. ${SHARED}`
  if (!status.trusted)
    return `On, but macOS needs you to allow it in ${VOLUME_KEYS_PERMISSION[status.permission]}. Until then, the volume keys work only on outputs with their own volume.`
  return 'Allowed, but the volume keys do not reach Neutrafi yet. It keeps trying. If this stays, quit Neutrafi and open it again.'
}

/** Settings › General: the keyboard volume keys and, on macOS, who handles them. */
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
  // The row of the switch that needs the permission also asks for it.
  const allow = (
    <Button
      size="sm"
      variant="secondary"
      disabled={busy}
      onClick={() => void run(requestVolumeKeys)}
      data-testid="volume-keys-allow"
    >
      Allow
    </Button>
  )
  const access = needsAccess && <VolumeKeysAccess permission={status.permission} />

  return (
    <>
      <Row
        label="Volume keys"
        action={
          <>
            {needsAccess && !status.takeOver && allow}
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
        <span data-testid="volume-keys-status">
          {status ? volumeKeysText(status) : 'Checking…'}
        </span>
        {!status?.takeOver && access}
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
      {status?.enabled && status.platform !== 'windows' && (
        <Row
          label="Neutrafi takes over all volume keys"
          action={
            <>
              {needsAccess && status.takeOver && allow}
              <Switch
                aria-label="Neutrafi takes over all volume keys"
                checked={status.takeOver}
                disabled={busy}
                onCheckedChange={(checked) => void run(() => setMediaKeysTakeOver(checked))}
                data-testid="volume-keys-take-over"
              />
            </>
          }
        >
          The keys then move every output in steps of 2 % and show only Neutrafi’s display.{' '}
          {needsAccess && status.takeOver
            ? `macOS needs you to allow it in ${VOLUME_KEYS_PERMISSION[status.permission]}.`
            : 'macOS asks for a much larger permission for that.'}
          {status.takeOver && access}
        </Row>
      )}
    </>
  )
}
