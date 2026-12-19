import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { hostRequestAccessibility } from '@/lib/hostApi'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** macOS only: explains the Accessibility prompt that the volume keys need. */
export function VolumeKeysStep({ trusted, onDone }: { trusted: boolean; onDone: () => void }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const allow = async () => {
    setBusy(true)
    try {
      await hostRequestAccessibility()
      onDone()
    } catch (e: unknown) {
      setError(messageOf(e))
      setBusy(false)
    }
  }

  if (trusted) {
    return (
      <div data-testid="wizard-step-volume-keys" className="flex flex-col gap-3">
        <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          Accessibility is already allowed, so Neutrafi handles the volume keys. You can switch them
          off later in Settings.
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
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        Neutrafi handles the volume keys, so the volume display and Neutrafi’s volume change
        together. macOS asks for Accessibility access to let it do that. It acts only on the volume
        keys. You can switch them off later in Settings.
      </p>
      {error && (
        <p role="alert" className="nf-notice px-3 py-2 text-[12px]" data-tone="danger">
          {error}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Button size="sm" variant="secondary" onClick={onDone} data-testid="wizard-volume-later">
          Not now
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
