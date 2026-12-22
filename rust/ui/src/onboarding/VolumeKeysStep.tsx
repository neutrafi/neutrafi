import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { VolumeKeysAccess } from '@/components/VolumeKeysAccess'
import {
  requestVolumeKeys,
  VOLUME_KEYS_PERMISSION,
  type VolumeKeysPermission,
} from '@/lib/volumeApi'
import { updateOnboarding } from './onboardingStore'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/**
 * macOS only: explains the permission that the volume keys need. It stays open
 * after Allow, since the steps to follow in System Settings are here.
 */
export function VolumeKeysStep({
  trusted,
  permission,
  onDone,
}: {
  trusted: boolean
  permission: VolumeKeysPermission
  onDone: () => void
}) {
  const [asked, setAsked] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const allow = async () => {
    setBusy(true)
    try {
      await requestVolumeKeys()
      updateOnboarding({ volumeKeysAsked: true })
      setAsked(true)
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  if (trusted) {
    return (
      <div data-testid="wizard-step-volume-keys" className="flex flex-col gap-3">
        <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          macOS allows it, so the volume keys work on every output. You can switch them off later in
          Settings.
        </p>
        <div className="flex justify-end">
          <Button size="sm" onClick={onDone} data-testid="wizard-volume-next">
            Next
          </Button>
        </div>
      </div>
    )
  }

  return (
    <div data-testid="wizard-step-volume-keys" className="flex flex-col gap-3">
      <div className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        <p>
          Some outputs, such as many HDMI displays and audio interfaces, have no volume of their
          own. There the volume keys can change Neutrafi’s volume. macOS allows that only with{' '}
          {VOLUME_KEYS_PERMISSION[permission]}. You can switch the keys off later in Settings.
        </p>
        <VolumeKeysAccess permission={permission} />
      </div>
      {error && (
        <p role="alert" className="nf-notice px-3 py-2 text-[12px]" data-tone="danger">
          {error}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Button size="sm" variant="secondary" onClick={onDone} data-testid="wizard-volume-later">
          {asked ? 'Next' : 'Not now'}
        </Button>
        <Button
          size="sm"
          onClick={() => void allow()}
          disabled={busy}
          data-testid="wizard-volume-allow"
        >
          Allow
        </Button>
      </div>
    </div>
  )
}
