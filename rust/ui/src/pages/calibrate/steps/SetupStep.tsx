import { useState, type ReactNode } from 'react'
import {
  AlertTriangle,
  Armchair,
  AudioWaveform,
  Check,
  Columns2,
  Mic,
  Speaker,
  Upload,
} from 'lucide-react'
import { Panel, Hint, Details, Segmented, type StepProps } from './shared'
import { Button } from '@/components/ui/button'
import { knownMicFromName, rememberMicForDevice, type KnownMic } from '@/lib/deviceHints'
import { isTauri } from '@/lib/api'
import { phoneCalibrationFor } from '@/lib/phoneCalibration'
import { MIC_FILES, timingInUse, type MicSource, type TimingReference } from '@/lib/survey'
import { useMicImport } from './MicStep'
import { ChangeSetupSheet } from './ChangeSetupSheet'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { NO_MIC_PROMPT_LINUX, WINDOWS_MIC_PRIVACY, hostOpenSystemSettings } from '@/lib/hostApi'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { usePhone } from '@/hooks/usePhone'
import { PhoneCalibrationPanel } from './PhoneCalibrationPanel'

/* ------------------------------------------------------------------ */
/* Step 1 — Confirm your setup                                         */
/* ------------------------------------------------------------------ */

export interface MicRowModel {
  /** The microphone the setup card names. */
  name: string
  /** The toned status line under the name. */
  detail: string
  tone: 'live' | 'warn' | null
  /** Variant body, shown under the status line. */
  body: string | null
  /** No calibration file on a device mic: offer the file import or an opt-out. */
  offersUpload: boolean
}

/**
 * The microphone row of the setup card, one variant per mic kind (the board's
 * "Confirm your setup · Other mics"). `phoneApproved` is the W16 phone-model
 * compensation flag (nf-room `phone_model`); the shipped table is empty, so
 * live phones render as uncalibrated until the owner measures models.
 */
export function micRow(input: {
  micSource: MicSource
  deviceName: string | null
  knownMic: KnownMic | null
  /** The calibration file in use, when one is active. */
  activeFile: { serial: string | null } | null
  phoneName: string | null
  phoneApproved: boolean
}): MicRowModel {
  const { micSource, deviceName, knownMic, activeFile, phoneName, phoneApproved } = input
  const name = micSource === 'phone' ? (phoneName ?? 'Your phone') : deviceName || 'No input'
  if (activeFile) {
    return {
      name,
      detail: activeFile.serial
        ? `Calibration for serial ${activeFile.serial} found`
        : 'Calibration file found',
      tone: 'live',
      body: null,
      offersUpload: false,
    }
  }
  if (micSource === 'phone') {
    return phoneApproved
      ? {
          name,
          detail: 'Approved model · built-in compensation',
          tone: 'live',
          body: 'Neutrafi has measured this phone model and corrects for it.',
          offersUpload: false,
        }
      : {
          name,
          detail: 'Uncalibrated phone',
          tone: 'warn',
          body: 'Correction covers the bass, 20–350 Hz. You can choose full range later.',
          offersUpload: false,
        }
  }
  return {
    name,
    detail: `${
      knownMic ? 'No calibration file' : 'Unknown mic'
    } · upload a calibration file or continue uncalibrated`,
    tone: 'warn',
    body: 'Without a file the mic is assumed flat.',
    offersUpload: true,
  }
}

/** One setup row: icon well, label, value, a toned detail line, then extras. */
function SetupRow({
  icon,
  label,
  value,
  detail,
  tone = null,
  testId,
  children,
}: {
  icon: ReactNode
  label: string
  value: string
  detail: string | null
  tone?: 'live' | 'warn' | null
  testId?: string
  children?: ReactNode
}) {
  return (
    <div
      className="flex items-start gap-3.5 border-b border-[var(--nf-color-border-subtle)] py-3.5 first:pt-0 last:border-b-0 last:pb-0"
      data-testid={testId}
    >
      <span
        className="nf-well flex h-9 w-9 shrink-0 items-center justify-center !rounded-full"
        aria-hidden="true"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</p>
        <p className="text-[14.5px] font-semibold leading-5">{value}</p>
        {detail && (
          <p
            className="mt-1 flex items-start gap-1.5 text-[12px] leading-4"
            style={{
              color:
                tone === 'live'
                  ? 'var(--nf-color-feedback-live)'
                  : tone === 'warn'
                    ? 'var(--nf-color-feedback-warning)'
                    : 'var(--nf-color-text-secondary)',
            }}
          >
            {tone === 'live' && <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />}
            {tone === 'warn' && (
              <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            )}
            <span>{detail}</span>
          </p>
        )}
        {children}
      </div>
    </div>
  )
}

const TIMING_COPY: Record<TimingReference, { value: string; detail: string }> = {
  acoustic: {
    value: 'Automatic (acoustic)',
    detail: 'Each sweep is lined up by its own sound. Arrival times need a loopback cable.',
  },
  loopback: { value: 'Loopback cable', detail: 'The loopback cable keeps time with each capture.' },
  none: { value: 'None · magnitude only', detail: 'No phase alignment or time-of-flight' },
}

const PHONE_TIMING = {
  value: 'Automatic (acoustic)',
  detail: 'A click before and after each sweep keeps the phone in time.',
}

const NEXT_STEPS: ReadonlyArray<[string, string]> = [
  ['Find your speakers', 'Hold the mic close to each one.'],
  ['Set your levels', 'Your usual listening volume.'],
  ['Measure around your seat', 'Hold still at a few spots.'],
  ['Choose a target and listen', 'Compare before and after.'],
]

export function SetupStep({
  state,
  engine,
  measurementAvailable = true,
  onPhoneTakesChange,
}: StepProps & {
  measurementAvailable?: boolean
  onPhoneTakesChange?: (unsaved: boolean) => void
}) {
  const { draft } = state
  const authorized = state.permission === 'authorized'
  const denied = state.permission === 'denied' || state.permission === 'restricted'
  const checking = state.devicesBusy || state.permissionBusy
  const permissionLabel = authorized
    ? 'Granted'
    : denied
      ? 'Denied'
      : state.permission === 'notDetermined'
        ? 'Not requested'
        : 'Unknown'
  const phoneMic = draft.setup.micSource === 'phone'
  const [changeOpen, setChangeOpen] = useState(false)
  // The phone names itself when it pairs; the label is what the row shows.
  const { phone, paired } = usePhone(draft.setup.phoneId)
  const phoneName = phone?.label ?? null
  const micImport = useMicImport(state, engine)
  const phoneCalibration = phone && phoneCalibrationFor(micImport.library, phone, paired)
  const host = useHostPermissions()
  const onMac = host?.platform === 'macos'
  const [settingsError, setSettingsError] = useState<string | null>(null)

  const selectedDevice = state.inputs.find((device) => device.uid === draft.setup.inputUid) ?? null
  const imported = draft.importedMic ?? null
  const importedActive = draft.micId === 'imported' && imported !== null
  const row = micRow({
    micSource: draft.setup.micSource ?? 'device',
    deviceName: selectedDevice?.name || draft.setup.input || null,
    knownMic: selectedDevice ? knownMicFromName(selectedDevice.name) : null,
    activeFile: importedActive ? imported : null,
    phoneName,
    // The shipped phone-model table is empty; no approved model is listed.
    phoneApproved: false,
  })
  const flat =
    !phoneMic && draft.micId === 'native' && draft.setup.flatMicFor === draft.setup.inputUid
  const flatNote = MIC_FILES[0].note
  const fileOrientation = importedActive ? (imported?.orientation ?? 0) : 0
  const mismatch = importedActive && fileOrientation !== draft.orientation

  const timingUsed = timingInUse(draft.setup)
  const timing = phoneMic ? PHONE_TIMING : TIMING_COPY[timingUsed]
  const pair = draft.setup.outputPair ?? 0

  if (!measurementAvailable) {
    return (
      <Panel title="Room measurement">
        <p className="text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
          {ROOM_MEASUREMENT_UNAVAILABLE} You can try the demo room or import a headphone profile
          from Calibrate.
        </p>
      </Panel>
    )
  }

  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]">
      <div className="flex flex-col gap-4">
        <Panel
          title="Your setup"
          right={
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setChangeOpen(true)}
              data-testid="setup-change"
            >
              Change
            </Button>
          }
        >
          <SetupRow
            icon={<Mic className="h-4 w-4" />}
            label="Microphone"
            value={row.name}
            detail={flat ? flatNote : row.detail}
            tone={flat ? null : row.tone}
            testId="setup-row-microphone"
          >
            {!flat && row.body && (
              <p className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                {row.body}
              </p>
            )}
            {!flat && row.offersUpload && (
              <div className="mt-2.5 flex flex-wrap gap-2">
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => micImport.openPicker()}
                  disabled={micImport.importing}
                  data-testid="setup-mic-upload"
                >
                  <Upload className="h-3.5 w-3.5" aria-hidden="true" />
                  Upload calibration file
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    engine.setMic('native', draft.orientation)
                    if (draft.setup.inputUid) rememberMicForDevice(draft.setup.inputUid, null)
                    engine.setSetup({ flatMicFor: draft.setup.inputUid })
                  }}
                  data-testid="setup-mic-uncalibrated"
                >
                  Continue uncalibrated
                </Button>
              </div>
            )}
            {importedActive && imported && (
              <div className="mt-2 space-y-2" data-testid="mic-file-details">
                <p
                  className="flex items-start gap-1.5 nf-notice px-3 py-2 text-[11px] leading-4"
                  data-tone="live"
                  data-testid="survey-mic-imported"
                >
                  {imported.model}
                  {imported.serial ? ` · serial ${imported.serial}` : ''} · {imported.pointCount}{' '}
                  points · {imported.minHz}–{imported.maxHz} Hz. Saved with this profile.
                </p>
                <Segmented
                  label="Microphone orientation"
                  value={String(state.draft.orientation) as '0' | '30' | '90'}
                  options={[
                    { value: '0', label: '0°' },
                    { value: '30', label: '30°' },
                    { value: '90', label: '90°' },
                  ]}
                  onChange={(value) => engine.setMic('imported', Number(value) as 0 | 30 | 90)}
                />
                <p
                  className="font-mono text-[11px] leading-4"
                  style={{
                    color: mismatch
                      ? 'var(--nf-color-feedback-warning)'
                      : 'var(--nf-color-text-secondary)',
                  }}
                >
                  {mismatch
                    ? `This file says ${fileOrientation}°, you chose ${state.draft.orientation}°.`
                    : `File says ${fileOrientation}° · capsule at the speaker pair.`}
                </p>
                <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  Point the capsule at the centre of the speaker pair.
                </p>
              </div>
            )}
            <p
              className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
              data-testid="mic-source-note"
            >
              {phoneMic
                ? 'You will pair your phone before the first position, and it records each sweep. The level check uses its live stream. Phone microphones are not reference grade.'
                : 'Use a measurement microphone connected to this computer, such as a UMIK-1 or an audio interface input.'}
            </p>
            {micImport.importError && (
              <p
                className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
                role="alert"
              >
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                {micImport.importError}
              </p>
            )}
          </SetupRow>

          <SetupRow
            icon={<Speaker className="h-4 w-4" />}
            label="Output"
            value={draft.setup.output || '—'}
            detail={`Speakers on outputs ${pair + 1} and ${pair + 2}`}
            testId="setup-row-output"
          />
          <SetupRow
            icon={<Columns2 className="h-4 w-4" />}
            label="Channels"
            value={draft.setup.channelMode === 'stereo' ? 'Left and right' : 'Both together'}
            detail={
              draft.setup.channelMode === 'stereo'
                ? 'Each speaker is measured on its own'
                : 'One sweep plays through both selected outputs. The summed response is applied to both channels.'
            }
            testId="setup-row-channels"
          />
          <SetupRow
            icon={<AudioWaveform className="h-4 w-4" />}
            label="Timing"
            value={timing.value}
            detail={timing.detail}
            testId="setup-row-timing"
          />
        </Panel>

        <Details
          summary="Advanced · Use a loopback cable for timing"
          testId="setup-timing-advanced"
        >
          <div>
            <p className="nf-label text-[11px]" id="survey-timing-label">
              Timing reference
            </p>
            <div className="mt-1 flex flex-wrap items-center gap-2">
              <select
                id="survey-timing"
                aria-labelledby="survey-timing-label"
                className="nf-select h-8 min-w-[180px]"
                value={draft.setup.timing}
                onChange={(event) =>
                  engine.setSetup({
                    timing: event.target.value as 'loopback' | 'acoustic' | 'none',
                    timingTested: false,
                  })
                }
              >
                <option value="loopback">Loopback · channel 2</option>
                <option value="acoustic">Automatic (acoustic)</option>
                <option value="none">None · magnitude only</option>
              </select>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  engine.setSetup({
                    timingTested: true,
                    timingMessage:
                      timingUsed === 'loopback'
                        ? 'Loopback reference selected. Timing is measured with each capture.'
                        : timingUsed === 'acoustic'
                          ? 'No reference to test. Each sweep is lined up by its own sound.'
                          : 'No phase alignment or time-of-flight',
                  })
                }}
              >
                Test reference
              </Button>
            </div>
            <p
              className="mt-1.5 flex items-center gap-1.5 font-mono text-[11px]"
              style={{
                color: draft.setup.timingTested
                  ? 'var(--nf-color-feedback-live)'
                  : 'var(--nf-color-feedback-warning)',
              }}
            >
              {draft.setup.timingTested ? (
                <Check className="h-3 w-3" aria-hidden="true" />
              ) : (
                <AlertTriangle className="h-3 w-3" aria-hidden="true" />
              )}
              {draft.setup.timingTested
                ? draft.setup.timingMessage
                : draft.setup.timing === 'none'
                  ? 'No phase alignment or time-of-flight'
                  : 'Test the reference before continuing.'}
            </p>
            {draft.setup.timing === 'loopback' && timingUsed !== 'loopback' && !phoneMic && (
              <Hint warn>
                This input has one channel, so it cannot take a loopback cable. The sweep still
                runs, but arrival times stay empty.
              </Hint>
            )}
          </div>
        </Details>

        {phoneMic && isTauri && (
          <PhoneCalibrationPanel
            // Recordings of one phone never go into the file of another.
            key={phone?.id}
            state={state}
            phone={phone}
            library={micImport.library}
            importText={micImport.importText}
            onUnsavedChange={onPhoneTakesChange}
          />
        )}
        {!phoneMic && (
          <Panel title="Microphone access" right={checking ? 'checking' : permissionLabel}>
            <div className="flex items-start gap-2">
              {authorized ? (
                <Check
                  className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-live)]"
                  aria-hidden="true"
                />
              ) : (
                <AlertTriangle
                  className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
                  aria-hidden="true"
                />
              )}
              <div className="min-w-0 flex-1">
                <p
                  className="text-[12px] font-semibold"
                  data-testid="permission-status"
                  role="status"
                >
                  {authorized
                    ? 'Neutrafi can use the microphone.'
                    : denied
                      ? 'Microphone access is denied.'
                      : 'Neutrafi needs microphone access to measure.'}
                </p>
                <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                  {authorized
                    ? `${state.inputs.length} input${state.inputs.length === 1 ? '' : 's'} found. Audio is captured locally; nothing is uploaded.`
                    : denied
                      ? host?.platform === 'windows'
                        ? 'Open Settings › Privacy & security › Microphone, let desktop apps access the microphone, then choose Refresh devices.'
                        : 'Open System Settings › Privacy & Security › Microphone, enable Neutrafi, then check again.'
                      : !onMac
                        ? host?.platform === 'linux'
                          ? NO_MIC_PROMPT_LINUX
                          : host?.platform === 'windows'
                            ? WINDOWS_MIC_PRIVACY
                            : ROOM_MEASUREMENT_UNAVAILABLE
                        : 'Allow microphone asks macOS for permission now. Without it Neutrafi cannot measure.'}
                </p>
                <div className="mt-2 flex flex-wrap gap-2">
                  {host?.platform !== 'windows' && (
                    <Button
                      size="sm"
                      onClick={() =>
                        denied ? void engine.loadDevices() : void engine.requestPermission()
                      }
                      disabled={checking || authorized}
                      title={authorized ? 'Neutrafi can already use the microphone.' : undefined}
                      data-testid="permission-request"
                    >
                      {denied ? 'Check again' : 'Allow microphone'}
                    </Button>
                  )}
                  {(denied || (host?.platform === 'windows' && !authorized)) &&
                    host?.canOpenSettings && (
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() =>
                          void hostOpenSystemSettings('microphone').catch((error: unknown) =>
                            setSettingsError(
                              error instanceof Error ? error.message : String(error),
                            ),
                          )
                        }
                      >
                        {host?.platform === 'windows' ? 'Open Settings' : 'Open System Settings'}
                      </Button>
                    )}
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => void engine.loadDevices()}
                    disabled={checking}
                  >
                    Refresh devices
                  </Button>
                </div>
                {state.devicesError && (
                  <p
                    className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
                    data-testid="devices-error"
                    role="alert"
                  >
                    <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                    {state.devicesError}
                  </p>
                )}
                {settingsError && (
                  <p
                    className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
                    role="alert"
                  >
                    <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                    {settingsError}
                  </p>
                )}
              </div>
            </div>
          </Panel>
        )}
      </div>

      <Panel title="What happens next" right="4 steps">
        <ol className="space-y-4">
          {NEXT_STEPS.map(([title, body], index) => (
            <li key={title} className="flex items-start gap-3">
              <span
                className="nf-step-badge shrink-0"
                data-state={index === 0 ? 'current' : 'todo'}
                aria-hidden="true"
              >
                {index + 1}
              </span>
              <div className="min-w-0">
                <p className="text-[13px] font-semibold leading-[18px]">{title}</p>
                <p className="text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                  {body}
                </p>
              </div>
            </li>
          ))}
        </ol>
        <p className="nf-notice mt-4 flex items-start gap-2.5 px-3.5 py-2.5 text-[12px] leading-[18px]">
          <Armchair
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          />
          From Set your levels on, sit at your main seat.
        </p>
      </Panel>

      {micImport.input}
      {changeOpen && (
        <ChangeSetupSheet
          state={state}
          engine={engine}
          micImport={micImport}
          phoneName={phoneName}
          phoneFile={phoneCalibration?.own ? phoneCalibration.file : null}
          onClose={() => setChangeOpen(false)}
        />
      )}
    </div>
  )
}
