import { useEffect, useState, type KeyboardEvent } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import {
  hostOpenSystemSettings,
  hostPermissions,
  hostRequestMicrophone,
  isHostSimulated,
  SOUND_UNAVAILABLE,
  NO_MIC_PROMPT_LINUX,
  NO_SYSTEM_AUDIO_PROMPT_LINUX,
  WINDOWS_MIC_PRIVACY,
  permissionLabel,
  type HostPermissions,
} from '@/lib/hostApi'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useMediaKeysStatus } from '@/hooks/useMediaKeysStatus'
import { connectionPrefix, getOutputsState, selectOutput, type AudioDevice } from '@/lib/outputsApi'
import { navigateTo } from './navigation'
import { closeWizard, getOnboarding, updateOnboarding } from './onboardingStore'
import { VolumeKeysStep } from './VolumeKeysStep'

export type CorrectionChoice = 'measure' | 'headphones' | 'skip'

const STEPS = ['Output', 'Permissions', 'Volume keys', 'Correction', 'Finish'] as const
type StepName = (typeof STEPS)[number]

const TITLES: Record<StepName, string> = {
  Output: 'Choose where sound goes',
  Permissions: 'Allow access',
  'Volume keys': 'Allow the volume keys',
  Correction: 'Correct your sound',
  Finish: 'You are set',
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** One Tab stop per group; the arrow keys move to an option and choose it. */
function radioKeys(count: number, index: number, choose: (index: number) => void) {
  return (event: KeyboardEvent<HTMLButtonElement>) => {
    const step =
      event.key === 'ArrowDown' || event.key === 'ArrowRight'
        ? 1
        : event.key === 'ArrowUp' || event.key === 'ArrowLeft'
          ? -1
          : 0
    if (step === 0) return
    event.preventDefault()
    const next = (index + step + count) % count
    const target = event.currentTarget.parentElement?.children[next]
    if (target instanceof HTMLElement) target.focus()
    choose(next)
  }
}

/**
 * Decision 13: guided four-step first run. Every step can be skipped, nothing
 * here changes audio except choosing the output you pick yourself.
 */
export function OnboardingWizard() {
  const [resumed] = useState(() => getOnboarding().volumeKeysAsked)
  const [step, setStep] = useState(resumed ? STEPS.indexOf('Volume keys') : 0)
  const [choice, setChoice] = useState<CorrectionChoice>('measure')
  const host = useHostPermissions()
  const { status: keys } = useMediaKeysStatus()
  // The volume-keys step is only for macOS, which asks for a permission.
  // Granted access only changes its text, so the step list never shifts mid-wizard.
  const steps = STEPS.filter(
    (name) => name !== 'Volume keys' || resumed || host?.platform === 'macos',
  )
  const current = steps[step]
  const canMeasure = host?.roomMeasurement !== false
  const effectiveChoice = !canMeasure && choice === 'measure' ? 'skip' : choice

  const finish = (after?: () => void) => {
    closeWizard()
    after?.()
  }
  const skipAll = () => {
    closeWizard()
  }

  const last = step === steps.length - 1
  const next = () => {
    // Next on the output step accepts the output already in use.
    if (current === 'Output') {
      void getOutputsState()
        .then((state) => state.activeOutputId && updateOnboarding({ outputConfirmed: true }))
        .catch(() => {})
    }
    if (current === 'Permissions') updateOnboarding({ permissionsSeen: true })
    setStep(step + 1)
  }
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
          onClick={() =>
            finish(effectiveChoice === 'skip' ? undefined : () => navigateTo('calibrate'))
          }
          data-testid="wizard-finish"
        >
          {effectiveChoice === 'skip' ? 'Done' : 'Done, take me there'}
        </Button>
      ) : (
        current !== 'Volume keys' && (
          <Button data-autofocus onClick={next} data-testid="wizard-next">
            Next
          </Button>
        )
      )}
    </>
  )

  return (
    <AccessibleDialog
      title={TITLES[current]}
      eyebrow={`Step ${step + 1} of ${steps.length} · ${current}`}
      description="Everything stays on this computer. You can change any of this later in Settings."
      onClose={skipAll}
      closeLabel="Skip setup"
      closeOnOutsideClick={false}
      footer={footer}
      testId="onboarding-wizard"
      widthClass="max-w-[560px]"
    >
      <ol className="mb-4 flex gap-1.5" aria-label="Setup progress">
        {steps.map((label, index) => (
          <li
            key={label}
            aria-current={index === step ? 'step' : undefined}
            className="nf-meter-track h-1.5 flex-1"
          >
            {index <= step && <span className="nf-meter-fill w-full" aria-hidden="true" />}
            <span className="sr-only">{`${label}${index < step ? ' (done)' : ''}`}</span>
          </li>
        ))}
      </ol>
      {current === 'Output' && <OutputStep />}
      {current === 'Permissions' && <PermissionsStep />}
      {current === 'Volume keys' && (
        <VolumeKeysStep
          trusted={keys?.trusted === true}
          permission={keys?.permission ?? 'inputMonitoring'}
          onDone={() => setStep(step + 1)}
        />
      )}
      {current === 'Correction' && (
        <CorrectionStep choice={effectiveChoice} onChoice={setChoice} canMeasure={canMeasure} />
      )}
      {current === 'Finish' && (
        <FinishStep choice={effectiveChoice} canMeasure={canMeasure} onFinish={finish} />
      )}
    </AccessibleDialog>
  )
}

function OutputStep() {
  const [devices, setDevices] = useState<AudioDevice[] | null>(null)
  const [activeId, setActiveId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [scanning, setScanning] = useState(false)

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

  // The same read the Outputs page uses for Scan again.
  const scan = () => {
    setScanning(true)
    getOutputsState()
      .then((state) => {
        setDevices(state.devices.filter((device) => device.kind === 'output' && device.connected))
        setActiveId(state.activeOutputId ?? null)
        setError(null)
      })
      .catch((e: unknown) => setError(messageOf(e)))
      .finally(() => setScanning(false))
  }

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
        <p role="alert" className="nf-notice mt-2 px-3 py-2 text-[12px]" data-tone="danger">
          {error}
        </p>
      )}
      {devices === null && !error && <p className="mt-3 text-[12px]">Looking for outputs…</p>}
      {devices?.length === 0 && (
        <div className="mt-3 flex flex-wrap items-center gap-3">
          <p className="mr-auto text-[12px]">
            No connected output found. Plug one in, then reopen.
          </p>
          <Button variant="secondary" size="sm" disabled={scanning} onClick={scan}>
            Scan again
          </Button>
        </div>
      )}
      <div role="radiogroup" aria-label="Output device" className="mt-3 flex flex-col gap-2">
        {devices?.map((device, index) => {
          const selected = device.id === activeId
          // Roving tabindex: the chosen output (or the first) is the one Tab reaches.
          const chosen = devices.findIndex((row) => row.id === activeId)
          const tabStop = (chosen === -1 ? 0 : chosen) === index
          return (
            <button
              key={device.id}
              type="button"
              role="radio"
              aria-checked={selected}
              tabIndex={tabStop ? 0 : -1}
              onKeyDown={radioKeys(devices.length, index, (next) => void choose(devices[next].id))}
              onClick={() => void choose(device.id)}
              className="nf-tile flex items-center gap-3 !rounded-[14px] px-3.5 py-2.5 text-left text-[13px]"
            >
              <span className="nf-radio" data-checked={selected} aria-hidden="true" />
              <span className="min-w-0 flex-1 truncate font-medium">{device.name}</span>
              <span className="shrink-0 text-[11px] tabular-nums text-[var(--nf-color-text-secondary)]">
                {connectionPrefix(device)}
                {(device.sampleRate / 1000).toFixed(1)} kHz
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
    // The user may change a switch in System Settings and come back.
    window.addEventListener('focus', refresh)
    return () => window.removeEventListener('focus', refresh)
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
        {perms?.liveCorrection === false
          ? `${SOUND_UNAVAILABLE} There is no audio access prompt to complete here. Nothing is recorded or uploaded.`
          : 'The microphone is only used when you measure your room. System audio access lets Neutrafi correct what other apps play. Neither is recorded or uploaded.'}
      </p>
      {isHostSimulated() && (
        <p className="nf-meta">Browser preview: these statuses are simulated.</p>
      )}
      {error && (
        <p role="alert" className="nf-notice px-3 py-2 text-[12px]" data-tone="danger">
          {error}
        </p>
      )}
      <div className="nf-tile !rounded-[14px] p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <p className="text-[13px] font-medium">Microphone</p>
            <p
              className="text-[11px] text-[var(--nf-color-text-secondary)]"
              data-testid="wizard-mic-status"
            >
              {perms
                ? perms.platform === 'linux'
                  ? NO_MIC_PROMPT_LINUX
                  : perms.platform === 'windows'
                    ? `${permissionLabel(perms.microphone)} · ${WINDOWS_MIC_PRIVACY}`
                    : permissionLabel(perms.microphone)
                : 'Checking…'}
            </p>
          </div>
          <div className="flex gap-2">
            {perms?.roomMeasurement !== false &&
              perms?.microphone === 'notDetermined' &&
              perms?.platform !== 'windows' && (
                <Button size="sm" onClick={() => void allow()} disabled={busy}>
                  Allow microphone
                </Button>
              )}
            {perms?.canOpenSettings && perms.microphone !== 'authorized' && (
              <Button size="sm" variant="secondary" onClick={() => void open('microphone')}>
                {perms.platform === 'windows' ? 'Open Settings' : 'Open System Settings'}
              </Button>
            )}
          </div>
        </div>
      </div>
      <div className="nf-tile !rounded-[14px] p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <p className="text-[13px] font-medium">System audio</p>
            <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
              {perms?.liveCorrection === false
                ? SOUND_UNAVAILABLE
                : perms?.platform === 'linux'
                  ? NO_SYSTEM_AUDIO_PROMPT_LINUX
                  : perms?.platform === 'windows'
                    ? 'Windows loads the Neutrafi effect in its audio service. There is no system audio permission prompt.'
                    : 'Your system asks when Neutrafi first starts correcting, right after this setup. It cannot be checked before that.'}
            </p>
          </div>
          {perms?.canOpenSettings && perms?.platform !== 'windows' && (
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
  canMeasure,
}: {
  choice: CorrectionChoice
  onChoice: (choice: CorrectionChoice) => void
  canMeasure: boolean
}) {
  const choices = canMeasure ? CHOICES : CHOICES.filter((item) => item.id !== 'measure')
  return (
    <div data-testid="wizard-step-correction">
      {!canMeasure && (
        <p className="nf-note mb-3 px-3 py-2 text-[12px] leading-[18px]" data-tone="warning">
          {ROOM_MEASUREMENT_UNAVAILABLE} You can try the demo room in Calibrate, or import a
          headphone profile.
        </p>
      )}
      <div role="radiogroup" aria-label="How to correct your sound" className="flex flex-col gap-2">
        {choices.map((item, index) => (
          <button
            key={item.id}
            type="button"
            role="radio"
            aria-checked={choice === item.id}
            tabIndex={choice === item.id ? 0 : -1}
            onKeyDown={radioKeys(choices.length, index, (next) => onChoice(choices[next].id))}
            onClick={() => onChoice(item.id)}
            className="nf-tile flex items-start gap-3 !rounded-[14px] px-3.5 py-3 text-left"
          >
            <span
              className="nf-radio mt-0.5"
              data-checked={choice === item.id}
              aria-hidden="true"
            />
            <span className="min-w-0">
              <span className="block text-[13px] font-medium">{item.label}</span>
              <span className="mt-0.5 block text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                {item.hint}
              </span>
            </span>
          </button>
        ))}
      </div>
    </div>
  )
}

function FinishStep({
  choice,
  canMeasure,
  onFinish,
}: {
  choice: CorrectionChoice
  canMeasure: boolean
  onFinish: (after?: () => void) => void
}) {
  return (
    <div data-testid="wizard-step-finish" className="flex flex-col gap-3">
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        {choice === 'measure' && 'Next: Calibrate, where you can start a room measurement.'}
        {choice === 'headphones' && 'Next: Calibrate, where you can import a headphone profile.'}
        {choice === 'skip' &&
          (canMeasure
            ? 'Nothing else is needed. Correction can be added any time from Calibrate.'
            : 'Nothing else is needed. You can try the demo room in Calibrate.')}
      </p>
      <div className="nf-tile !rounded-[14px] p-4">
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
