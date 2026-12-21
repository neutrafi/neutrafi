import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { useMediaKeysStatus } from '@/hooks/useMediaKeysStatus'
import { hostOpenSystemSettings } from '@/lib/hostApi'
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
 * Explains that macOS lost Accessibility access for the volume keys after an
 * update. The onboarding step asks the first time; this shows once onboarding
 * is done and goes away by itself when trust arrives.
 */
export function VolumeKeysNotice() {
  const { status } = useMediaKeysStatus()
  const { state: onboarding } = useOnboarding()
  const [dismissed, setDismissed] = useState(readDismissed)
  const [error, setError] = useState<string | null>(null)

  if (
    !onboarding.wizardDone ||
    dismissed ||
    status?.platform !== 'macos' ||
    !status.enabled ||
    status.trusted
  ) {
    return null
  }

  const openAccessibility = async () => {
    try {
      await hostOpenSystemSettings('accessibility')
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
      <p className="min-w-0 flex-1 text-[12px] leading-[18px]">
        The volume keys don&apos;t reach Neutrafi. macOS needs you to allow it again in
        Accessibility. If Neutrafi is already on there, switch it off and on.
      </p>
      {error && (
        <p role="alert" className="w-full text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
      <Button size="sm" variant="secondary" onClick={() => void openAccessibility()}>
        Open Accessibility settings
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
