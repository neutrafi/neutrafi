import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import * as api from '@/lib/api'
import { needsOutputChange } from '@/lib/correctionStatus'
import { hostOpenSystemSettings } from '@/lib/hostApi'

interface Outcome {
  tone: 'success' | 'cancelled' | 'error'
  message: string
}

/**
 * Windows: correction is not set up on the default output until its effect is
 * installed for that output. Explains the administrator prompt first, then
 * runs `neutrafi effect setup --output <id>` elevated and reports cancel,
 * failure and success. With the output's audio enhancements off, it opens the
 * Sound settings instead. `missed` is a sentence on what the user does not hear.
 */
export function EffectSetupNotice({ missed = '' }: { missed?: string }) {
  const { audio } = useSystemAudio()
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [outcome, setOutcome] = useState<Outcome | null>(null)
  const [finishedFor, setFinishedFor] = useState<string | null>(null)
  const enhancementsOff = audio.effectState === 'enhancements_off'
  const missing = needsOutputChange(audio.effectState) && !enhancementsOff
  const [wasMissing, setWasMissing] = useState(missing)
  if (missing !== wasMissing) {
    setWasMissing(missing)
    // Missing again, after a removal or a driver update: the last result is out of date.
    if (missing) {
      setFinishedFor(null)
      setOutcome(null)
    }
  }
  const name = audio.setupOutputName ?? 'this output'
  const outputId = audio.setupOutputId ?? ''
  const message = audio.message || `Correction is not set up on ${name}.`

  const finished = finishedFor === outputId

  const setup = missing && !finished
  if (!setup && !enhancementsOff && !outcome) return null

  const confirm = async () => {
    if (!outputId || busy) return
    setBusy(true)
    setOutcome(null)
    try {
      await api.effectSetup(outputId)
      setOutcome({ tone: 'success', message: `Correction is set up on ${name}.` })
      setFinishedFor(outputId)
      setOpen(false)
    } catch (cause) {
      const code =
        typeof cause === 'object' && cause !== null && 'code' in cause
          ? String((cause as { code: unknown }).code)
          : ''
      if (code === 'effect.setup_cancelled') {
        setOutcome({ tone: 'cancelled', message: 'Setup was cancelled. Nothing changed.' })
      } else {
        setOutcome({
          tone: 'error',
          message: cause instanceof Error ? cause.message : String(cause),
        })
      }
      setOpen(false)
    } finally {
      setBusy(false)
    }
  }

  const openSoundSettings = async () => {
    try {
      await hostOpenSystemSettings('sound')
    } catch (cause) {
      setOutcome({ tone: 'error', message: cause instanceof Error ? cause.message : String(cause) })
    }
  }

  return (
    <>
      {(setup || enhancementsOff) && (
        <div
          role="status"
          className="nf-note mb-4 flex-wrap items-center !px-3.5 !py-2.5"
          data-tone="warning"
          data-testid="effect-setup-notice"
        >
          <span className="min-w-0 flex-1 text-[12px] leading-4 text-foreground">
            {`${missed} ${message}`.trim()}
          </span>
          {enhancementsOff ? (
            <Button type="button" size="sm" onClick={() => void openSoundSettings()}>
              Open Sound settings
            </Button>
          ) : (
            <Button
              type="button"
              size="sm"
              onClick={() => {
                setOutcome(null)
                setOpen(true)
              }}
              data-testid="effect-setup-open"
            >
              Set up
            </Button>
          )}
        </div>
      )}
      {outcome && (
        <p
          role={outcome.tone === 'error' ? 'alert' : 'status'}
          className="mb-4 text-[12px] leading-4"
          data-tone={outcome.tone === 'error' ? 'danger' : outcome.tone}
          data-testid="effect-setup-outcome"
          style={{
            color:
              outcome.tone === 'error'
                ? 'var(--nf-color-feedback-danger)'
                : outcome.tone === 'success'
                  ? 'var(--nf-color-feedback-live)'
                  : 'var(--nf-color-text-secondary)',
          }}
        >
          {outcome.message}
        </p>
      )}
      {open && (
        <AccessibleDialog
          title={`Set up correction on ${name}?`}
          description="Windows will ask for an administrator. Sound stops for a moment while Neutrafi sets up the effect. Nothing else changes."
          onClose={() => {
            if (!busy) setOpen(false)
          }}
          closeLabel="Close set up"
          testId="effect-setup-dialog"
          footer={
            <>
              <Button
                type="button"
                variant="ghost"
                disabled={busy}
                onClick={() => setOpen(false)}
                data-testid="effect-setup-cancel"
              >
                Cancel
              </Button>
              <Button
                type="button"
                disabled={busy || !outputId}
                onClick={() => void confirm()}
                data-testid="effect-setup-confirm"
              >
                {busy ? 'Waiting for the administrator…' : 'Set up'}
              </Button>
            </>
          }
        >
          <p className="text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
            The effect runs inside the Windows audio service for the default output. You can remove
            it later with <code>neutrafi effect remove</code>.
          </p>
        </AccessibleDialog>
      )}
    </>
  )
}
