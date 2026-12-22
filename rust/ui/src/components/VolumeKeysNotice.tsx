import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { VolumeKeysAccess } from '@/components/VolumeKeysAccess'
import { useMediaKeysStatus } from '@/hooks/useMediaKeysStatus'
import { requestVolumeKeys, VOLUME_KEYS_PERMISSION } from '@/lib/volumeApi'
import { useOnboarding } from '@/onboarding/onboardingStore'

const DISMISSED_KEY = 'neutrafi.volumeKeysNotice.dismissed.v1'

function readDismissed(): boolean {
  try {
    return window.sessionStorage.getItem(DISMISSED_KEY) === '1'
  } catch {
    return false
  }
}

function saveDismissed(): void {
  try {
    window.sessionStorage.setItem(DISMISSED_KEY, '1')
  } catch {
    // Storage unavailable: Later still hides it for this page view.
  }
}

/**
 * Says that macOS does not let Neutrafi have the volume keys, as after an
 * update that changed the app's signature. First launch asks the first time;
 * this shows once that is done and goes away by itself when access arrives.
 * macOS itself changes an output with its own volume (`ownVolume`), so there
 * only a user who wants Neutrafi to take the keys over misses something.
 */
export function VolumeKeysNotice({ ownVolume }: { ownVolume: boolean }) {
  const { status, setStatus } = useMediaKeysStatus()
  const { state: onboarding } = useOnboarding()
  const [dismissed, setDismissed] = useState(readDismissed)
  const [error, setError] = useState<string | null>(null)

  if (
    !onboarding.wizardDone ||
    dismissed ||
    status?.platform !== 'macos' ||
    !status.enabled ||
    status.trusted ||
    (ownVolume && !status.takeOver)
  ) {
    return null
  }

  const allow = async () => {
    try {
      setStatus(await requestVolumeKeys())
      setError(null)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    }
  }

  return (
    <div
      role="status"
      className="nf-notice flex flex-wrap items-center gap-3 px-3.5 py-2.5"
      data-testid="volume-keys-notice"
    >
      <div className="w-full text-[12px] leading-[18px]">
        <p>
          {status.takeOver
            ? 'Neutrafi cannot take over the volume keys.'
            : 'This output has no volume of its own, and the volume keys don’t reach Neutrafi.'}{' '}
          macOS needs you to allow it in {VOLUME_KEYS_PERMISSION[status.permission]}.
        </p>
        <VolumeKeysAccess permission={status.permission} />
      </div>
      {error && (
        <p role="alert" className="w-full text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
      <Button size="sm" variant="secondary" onClick={() => void allow()}>
        Allow
      </Button>
      <Button
        size="sm"
        variant="ghost"
        onClick={() => {
          saveDismissed()
          setDismissed(true)
        }}
      >
        Later
      </Button>
    </div>
  )
}
