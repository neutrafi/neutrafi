import { useEffect, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import {
  hostOpenSystemSettings,
  hostPermissions,
  hostRequestMicrophone,
  isHostSimulated,
  permissionLabel,
  type HostPermissions,
} from '@/lib/hostApi'
import { getOutputsState, selectOutput, type AudioDevice } from '@/lib/outputsApi'
import { cn } from '@/lib/utils'
import { navigateTo } from './navigation'
import { closeWizard, updateOnboarding } from './onboardingStore'

export type CorrectionChoice = 'measure' | 'headphones' | 'skip'

const STEPS = ['Output', 'Permissions', 'Correction', 'Finish'] as const

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/**
 * Decision 13: guided four-step first run. Every step can be skipped, nothing
 * here changes audio except choosing the output you pick yourself.
 */
export function OnboardingWizard() {
  const [step, setStep] = useState(0)
  const [choice, setChoice] = useState<CorrectionChoice>('measure')

  const finish = (after?: () => void) => {
    closeWizard()
    after?.()
  }
  const skipAll = () => {
    closeWizard()
  }

  const last = step === STEPS.length - 1
  const footer = (
    <>
      <Button variant="ghost" onClick={skipAll} data-testid="wizard-skip">
        Skip setup
      </Button>
      <span className="flex-1" />
      {step > 0 && (
        <Button variant="secondary" onClick={() => setStep(step - 1)}>
          Back
        </Button>
      )}
      {last ? (
        <Button
          onClick={() => finish(choice === 'skip' ? undefined : () => navigateTo('calibrate'))}
          data-testid="wizard-finish"
        >
          {choice === 'skip' ? 'Done' : 'Done, take me there'}
        </Button>
      ) : (
        <Button onClick={() => setStep(step + 1)} data-testid="wizard-next">
          Next
        </Button>
      )}
    </>
  )

  return (
    <AccessibleDialog
      title={
        step === 0
          ? 'Choose where sound goes'
          : step === 1
            ? 'Allow access'
            : step === 2
              ? 'Correct your sound'
              : 'You are set'
      }
      eyebrow={`Step ${step + 1} of ${STEPS.length} · ${STEPS[step]}`}
      description="Everything stays on this computer. You can change any of this later in Settings."
      onClose={skipAll}
      closeLabel="Skip setup"
      footer={footer}
      testId="onboarding-wizard"
      widthClass="max-w-[560px]"
    >
      <ol className="mb-4 flex gap-1.5" aria-label="Setup progress">
        {STEPS.map((label, index) => (
          <li
            key={label}
            aria-current={index === step ? 'step' : undefined}
            className={cn(
              'h-1 flex-1 rounded-full',
              index <= step ? 'bg-[var(--accent)]' : 'bg-[var(--nf-color-border-default)]',
            )}
          >
            <span className="sr-only">{`${label}${index < step ? ' (done)' : ''}`}</span>
          </li>
        ))}
      </ol>
      {step === 0 && <OutputStep />}
      {step === 1 && <PermissionsStep />}
      {step === 2 && <CorrectionStep choice={choice} onChoice={setChoice} />}
      {step === 3 && <FinishStep choice={choice} onFinish={finish} />}
    </AccessibleDialog>
  )
}

function OutputStep() {
  const [devices, setDevices] = useState<AudioDevice[] | null>(null)
  const [activeId, setActiveId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    getOutputsState()
      .then((state) => {
        if (cancelled) return
        setDevices(state.devices.filter((device) => device.kind === 'output' && device.connected))
        setActiveId(state.activeOutputId ?? null)
      })
      .catch((e: unknown) => !cancelled && setError(messageOf(e)))
    return () => {
      cancelled = true
    }
  }, [])

  const choose = async (id: string) => {
    try {
      await selectOutput(id)
      setActiveId(id)
      setError(null)
      updateOnboarding({ outputConfirmed: true })
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  return (
    <div data-testid="wizard-step-output">
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        Pick the speakers or headphones you listen on. Neutrafi corrects what plays through it.
      </p>
      {error && (
        <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
      {devices === null && !error && <p className="mt-3 text-[12px]">Looking for outputs…</p>}
      {devices?.length === 0 && (
        <p className="mt-3 text-[12px]">No connected output found. Plug one in, then reopen.</p>
      )}
      <div role="radiogroup" aria-label="Output device" className="mt-3 flex flex-col gap-1.5">
        {devices?.map((device) => {
          const selected = device.id === activeId
          return (
            <button
              key={device.id}
              type="button"
              role="radio"
              aria-checked={selected}
              onClick={() => void choose(device.id)}
              className={cn(
                'flex items-center justify-between gap-3 rounded-control border px-3 py-2 text-left text-[13px] transition-colors',
                selected
                  ? 'border-[var(--accent-focus)] bg-[var(--nf-color-selection-bg)] text-[var(--nf-color-selection-fg)]'
                  : 'border-[var(--nf-color-border-default)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
              )}
            >
              <span className="min-w-0 truncate font-medium">{device.name}</span>
              <span className="shrink-0 text-[11px]">
                {device.transport} · {(device.sampleRate / 1000).toFixed(1)} kHz
              </span>
            </button>
          )
        })}
      </div>
    </div>
  )
}

function PermissionsStep() {
  const [perms, setPerms] = useState<HostPermissions | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const refresh = () =>
    hostPermissions()
      .then(setPerms)
      .catch((e: unknown) => setError(messageOf(e)))
  useEffect(() => {
    void refresh()
  }, [])

  const allow = async () => {
    setBusy(true)
    try {
      await hostRequestMicrophone()
      setError(null)
      await refresh()
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }
  const open = async (pane: 'microphone' | 'systemAudio') => {
    try {
      await hostOpenSystemSettings(pane)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  return (
    <div data-testid="wizard-step-permissions" className="flex flex-col gap-3">
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        The microphone is only used when you measure your room. System audio access lets Neutrafi
        correct what other apps play. Neither is recorded or uploaded.
      </p>
      {isHostSimulated() && (
        <p className="nf-meta">Browser preview: these statuses are simulated.</p>
      )}
      {error && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
      <div className="rounded-control border border-[var(--nf-color-border-default)] p-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <p className="text-[13px] font-medium">Microphone</p>
            <p
              className="text-[11px] text-[var(--nf-color-text-secondary)]"
              data-testid="wizard-mic-status"
            >
              {perms ? permissionLabel(perms.microphone) : 'Checking…'}
            </p>
          </div>
          <div className="flex gap-2">
            {perms?.microphone === 'notDetermined' && (
              <Button size="sm" onClick={() => void allow()} disabled={busy}>
                Allow microphone
              </Button>
            )}
            {perms?.canOpenSettings && perms.microphone !== 'authorized' && (
              <Button size="sm" variant="secondary" onClick={() => void open('microphone')}>
                Open System Settings
              </Button>
            )}
          </div>
        </div>
      </div>
      <div className="rounded-control border border-[var(--nf-color-border-default)] p-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <p className="text-[13px] font-medium">System audio</p>
            <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
              Your system asks the first time Neutrafi starts correcting. It cannot be checked
              before that.
            </p>
          </div>
          {perms?.canOpenSettings && (
            <Button size="sm" variant="secondary" onClick={() => void open('systemAudio')}>
              Open System Settings
            </Button>
          )}
        </div>
      </div>
    </div>
  )
}

const CHOICES: ReadonlyArray<{ id: CorrectionChoice; label: string; hint: string }> = [
  {
    id: 'measure',
    label: 'Measure my room',
    hint: 'Play test sweeps and record them with a microphone. About 10 minutes.',
  },
  {
    id: 'headphones',
    label: 'Import a headphone profile',
    hint: 'Use a correction file you downloaded for your headphones.',
  },
  {
    id: 'skip',
    label: 'Skip for now',
    hint: 'Keep the sound as it is. The Home checklist will remind you.',
  },
]

function CorrectionStep({
  choice,
  onChoice,
}: {
  choice: CorrectionChoice
  onChoice: (choice: CorrectionChoice) => void
}) {
  return (
    <div data-testid="wizard-step-correction">
      <div
        role="radiogroup"
        aria-label="How to correct your sound"
        className="flex flex-col gap-1.5"
      >
        {CHOICES.map((item) => (
          <button
            key={item.id}
            type="button"
            role="radio"
            aria-checked={choice === item.id}
            onClick={() => onChoice(item.id)}
            className={cn(
              'rounded-control border px-3 py-2 text-left transition-colors',
              choice === item.id
                ? 'border-[var(--accent-focus)] bg-[var(--nf-color-selection-bg)] text-[var(--nf-color-selection-fg)]'
                : 'border-[var(--nf-color-border-default)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
            )}
          >
            <span className="block text-[13px] font-medium">{item.label}</span>
            <span className="block text-[11px] leading-4">{item.hint}</span>
          </button>
        ))}
      </div>
    </div>
  )
}

function FinishStep({
  choice,
  onFinish,
}: {
  choice: CorrectionChoice
  onFinish: (after?: () => void) => void
}) {
  return (
    <div data-testid="wizard-step-finish" className="flex flex-col gap-3">
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        {choice === 'measure' && 'Next: Calibrate, where you can start a room measurement.'}
        {choice === 'headphones' && 'Next: Calibrate, where you can import a headphone profile.'}
        {choice === 'skip' &&
          'Nothing else is needed. Correction can be added any time from Calibrate.'}
      </p>
      <div className="rounded-control border border-[var(--nf-color-border-default)] p-3">
        <p className="text-[13px] font-medium">Optional</p>
        <div className="mt-2 flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="secondary"
            onClick={() => onFinish(() => navigateTo('settings', 'plugin'))}
          >
            Set up the plugin
          </Button>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => onFinish(() => navigateTo('settings', 'remote'))}
          >
            Pair a phone
          </Button>
        </div>
        <p className="mt-2 text-[11px] text-[var(--nf-color-text-secondary)]">
          The plugin brings the same correction into your music software. A phone can act as the
          measurement microphone.
        </p>
      </div>
    </div>
  )
}
