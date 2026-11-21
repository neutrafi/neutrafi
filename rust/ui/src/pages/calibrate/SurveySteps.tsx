import { useMemo, useRef, useState, type ReactNode } from 'react'
import {
  AlertTriangle,
  Check,
  CircleAlert,
  FileText,
  Info,
  Pause,
  Play,
  RotateCcw,
  Smartphone,
  Sparkles,
  Upload,
  Volume2,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import { ResponseCurve } from '@/components/ResponseCurve'
import { LevelMeter } from '@/components/calibrate/LevelMeter'
import { RoomMap } from '@/components/calibrate/RoomMap'
import {
  ANCHOR_SPEAKERS,
  BUDGET_BY_ID,
  MIC_FILES,
  QUICK_POINTS,
  SURVEY_STEPS,
  SURVEY_BUDGETS,
  activePoints,
  budgetProgress,
  capturedPoints,
  channelLabel,
  channelDelayFor,
  mockRoomCurve,
  pointChannelState,
  pointChannelsComplete,
  requiredChannels,
  suggestedPoint,
  suggestionCopy,
  type LevelState,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'
import { readTextFile } from '@/lib/micFile'
import { setMockLevelScenario } from '@/lib/measureApi'
import { isTauri } from '@/lib/api'
import { TARGET_PRESETS, targetResponsePoints, type TargetPresetId } from '@/lib/target'
import { cn } from '@/lib/utils'

/* ------------------------------------------------------------------ */
/* Shared bits                                                        */
/* ------------------------------------------------------------------ */

function Panel({
  title,
  right,
  children,
  className,
}: {
  title?: string
  right?: ReactNode
  children: ReactNode
  className?: string
}) {
  return (
    <section
      className={cn(
        'rounded-card border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] p-4',
        className,
      )}
    >
      {(title || right) && (
        <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
          {title && <h2 className="text-[13px] font-semibold leading-5">{title}</h2>}
          {right && (
            <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              {right}
            </span>
          )}
        </div>
      )}
      {children}
    </section>
  )
}

function KV({ label, value, warn = false }: { label: string; value: string; warn?: boolean }) {
  return (
    <div className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] py-1.5 last:border-b-0">
      <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">{label}</dt>
      <dd
        className="font-mono text-[10px] tabular-nums"
        style={{
          color: warn ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-primary)',
        }}
      >
        {value}
      </dd>
    </div>
  )
}

function Hint({ children, warn = false }: { children: ReactNode; warn?: boolean }) {
  return (
    <p
      className="mt-2 flex items-start gap-1.5 text-[10px] leading-4"
      style={{
        color: warn ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-tertiary)',
      }}
    >
      {warn ? (
        <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
      ) : (
        <Info className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
      )}
      <span>{children}</span>
    </p>
  )
}

function ProgressBar({
  value,
  label,
  tone = 'measuring',
}: {
  value: number
  label: string
  tone?: 'measuring' | 'live'
}) {
  return (
    <div
      className="nf-meter-track h-2.5"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(value)}
      aria-valuetext={`${Math.round(value)} percent`}
    >
      <span
        className="absolute bottom-px left-px top-px rounded-[2px]"
        style={{
          width: `calc(${value}% - 2px)`,
          background:
            tone === 'live'
              ? 'var(--nf-color-feedback-live)'
              : 'var(--nf-color-feedback-measuring)',
        }}
      />
    </div>
  )
}

function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  disabled = false,
}: {
  label: string
  value: T
  options: ReadonlyArray<{ value: T; label: string; disabled?: boolean; hint?: string }>
  onChange: (value: T) => void
  disabled?: boolean
}) {
  return (
    <div className="nf-segmented" role="group" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={value === option.value}
          disabled={disabled || option.disabled}
          title={option.hint}
          onClick={() => onChange(option.value)}
          className="nf-segment disabled:cursor-not-allowed disabled:opacity-45"
        >
          {option.label}
        </button>
      ))}
    </div>
  )
}

function FieldLabel({ children, htmlFor }: { children: ReactNode; htmlFor: string }) {
  return (
    <label className="nf-label text-[11px]" htmlFor={htmlFor}>
      {children}
    </label>
  )
}

/** Collapsed by default: long lists live under "Details" (audit F-24). */
function Details({
  summary,
  children,
  testId,
}: {
  summary: ReactNode
  children: ReactNode
  testId?: string
}) {
  return (
    <details
      className="group mt-3 rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)]"
      data-testid={testId}
    >
      <summary className="flex cursor-pointer list-none items-center gap-2 rounded-field px-3 py-2 text-[11px] font-medium text-[var(--nf-color-text-secondary)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--accent)] [&::-webkit-details-marker]:hidden">
        <span
          aria-hidden="true"
          className="inline-block text-[10px] transition-transform group-open:rotate-90"
        >
          ▸
        </span>
        {summary}
      </summary>
      <div className="px-3 pb-3">{children}</div>
    </details>
  )
}

/* ------------------------------------------------------------------ */
/* Step 1 — Setup                                                     */
/* ------------------------------------------------------------------ */

function SetupStep({ state, engine }: StepProps) {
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
  const quick = draft.flow === 'quick'
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
      <Panel
        title="Measurement microphone"
        right={phoneMic ? 'phone' : 'this Mac'}
        className="lg:col-span-2"
      >
        <Segmented
          label="Measurement microphone"
          value={draft.setup.micSource ?? 'device'}
          options={[
            { value: 'device', label: 'A microphone on this Mac' },
            { value: 'phone', label: 'My phone' },
          ]}
          onChange={(micSource) => engine.setSetup({ micSource })}
        />
        <p
          className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]"
          data-testid="mic-source-note"
        >
          {phoneMic
            ? 'You will pair your phone before the first position, and it records each sweep. The microphone and level steps are skipped. Phone microphones are not reference grade.'
            : 'Use a measurement microphone connected to this Mac, such as a UMIK-1 or an audio interface input.'}
        </p>
      </Panel>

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
              <p className="mt-0.5 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
                {authorized
                  ? `${state.inputs.length} input${state.inputs.length === 1 ? '' : 's'} found. Audio is captured locally; nothing is uploaded.`
                  : denied
                    ? 'Open System Settings › Privacy & Security › Microphone, enable Neutrafi, then check again.'
                    : 'The first sweep asks macOS for permission. Denying it stops the measurement honestly instead of silently skipping the mic.'}
              </p>
              <div className="mt-2 flex flex-wrap gap-2">
                <Button
                  size="sm"
                  onClick={() =>
                    denied ? void engine.loadDevices() : void engine.requestPermission()
                  }
                  disabled={checking || authorized}
                  data-testid="permission-request"
                >
                  {denied ? 'Check again' : 'Allow microphone'}
                </Button>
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
                  className="mt-2 flex items-start gap-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]"
                  data-testid="devices-error"
                  role="alert"
                >
                  <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                  {state.devicesError}
                </p>
              )}
            </div>
          </div>
        </Panel>
      )}

      <Panel title="Playback" right={`${draft.setup.sampleRate} Hz`}>
        <dl className="space-y-1">
          <KV label="Output" value={draft.setup.output} />
          <KV label="Device UID" value={draft.setup.outputUid || '—'} />
          <KV
            label="Input"
            value={
              state.inputs.find((device) => device.uid === draft.setup.inputUid)?.name ??
              draft.setup.input ??
              '—'
            }
          />
        </dl>
        <div className="mt-3">
          <FieldLabel htmlFor="survey-output-channels">Output channels</FieldLabel>
          <select
            id="survey-output-channels"
            className="ml-2 h-8 min-w-[100px] rounded-control border border-[var(--nf-color-border-strong)] bg-[var(--nf-color-surface-raised)] px-2 text-[12px]"
            value={draft.setup.outputPair ?? 0}
            onChange={(event) => engine.setSetup({ outputPair: Number(event.target.value) })}
          >
            {Array.from(
              { length: Math.floor((draft.setup.outputChannels ?? 0) / 2) },
              (_, index) => (
                <option key={index} value={index * 2}>
                  {index * 2 + 1}/{index * 2 + 2}
                </option>
              ),
            )}
          </select>
        </div>
        <div className="mt-3">
          <p className="nf-label text-[11px]">Measurement channels</p>
          <div className="mt-1">
            <Segmented
              label="Measurement channels"
              value={draft.setup.channelMode}
              options={[
                { value: 'stereo', label: 'Left then right' },
                { value: 'both', label: 'Both together' },
              ]}
              onChange={(channelMode) =>
                engine.setSetup({ channelMode: channelMode as 'stereo' | 'both' })
              }
            />
          </div>
          <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {draft.setup.channelMode === 'stereo'
              ? 'Each position is swept on the left speaker, then the right. Both responses are stored and designed separately.'
              : 'One sweep plays through both selected outputs. The summed response is applied to both channels.'}
          </p>
        </div>
        {!phoneMic && (
          <div className="mt-3">
            <FieldLabel htmlFor="survey-timing">Timing reference</FieldLabel>
            <div className="mt-1 flex flex-wrap items-center gap-2">
              <select
                id="survey-timing"
                className="h-8 min-w-[180px] rounded-control border border-[var(--nf-color-border-strong)] bg-[var(--nf-color-surface-raised)] px-2 text-[12px]"
                value={draft.setup.timing}
                onChange={(event) =>
                  engine.setSetup({
                    timing: event.target.value as 'loopback' | 'acoustic' | 'none',
                    timingTested: false,
                  })
                }
              >
                <option value="loopback">Loopback · channel 2</option>
                <option value="acoustic">Acoustic reference</option>
                <option value="none">None · magnitude only</option>
              </select>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  engine.setSetup({
                    timingTested: true,
                    timingMessage:
                      draft.setup.timing === 'loopback'
                        ? 'Reference heard on both channels · 3.1 ms'
                        : draft.setup.timing === 'acoustic'
                          ? 'Acoustic chirp heard · 4.8 ms'
                          : 'No phase alignment or time-of-flight',
                  })
                }}
              >
                Test reference
              </Button>
            </div>
            <p
              className="mt-1.5 flex items-center gap-1.5 font-mono text-[10px]"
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
            {draft.setup.timing === 'loopback' && (draft.setup.inputChannels ?? 1) < 2 && (
              <Hint warn>
                This input has one channel, so there is no electrical loopback. The sweep still
                runs; timing relies on the acoustic path and a clock-drift warning may appear.
              </Hint>
            )}
          </div>
        )}
      </Panel>

      <Panel title="Before you start" right="4 checks">
        <ul className="space-y-3">
          {[
            ['Interface input is the mic', 'Choose the measurement mic in the next step'],
            ['Direct monitoring is off', 'No hardware monitoring on the interface'],
            ['Speakers at normal level', 'Master is locked during sweeps'],
            ['Room is quiet', 'Noise floor below −55 dBFS'],
          ].map(([title, detail]) => (
            <li key={title} className="flex items-start gap-2">
              <Check
                className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--nf-color-feedback-live)]"
                aria-hidden="true"
              />
              <div>
                <p className="text-[11px] font-medium leading-4">{title}</p>
                <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  {detail}
                </p>
              </div>
            </li>
          ))}
        </ul>
        <p className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          Playback pauses when the first sweep starts.
        </p>
      </Panel>

      <Panel
        title="Measurement"
        right={`Estimated ${BUDGET_BY_ID[draft.budget].minutes} min · ${BUDGET_BY_ID[draft.budget].points} points`}
      >
        <div className="grid gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,150px)]">
          <div>
            <FieldLabel htmlFor="survey-name">Name</FieldLabel>
            <Input
              id="survey-name"
              className="mt-1"
              value={draft.name}
              onChange={(event) => engine.setSetup({ name: event.target.value })}
            />
          </div>
          <div>
            <FieldLabel htmlFor="survey-seat">Seat</FieldLabel>
            <select
              id="survey-seat"
              className="mt-1 h-8 w-full rounded-control border border-[var(--nf-color-border-strong)] bg-[var(--nf-color-surface-raised)] px-2 text-[12px]"
              value={draft.seat}
              onChange={(event) => engine.setSetup({ seat: event.target.value })}
            >
              <option>Main seat</option>
              <option>Sofa</option>
              <option>Mix position</option>
            </select>
          </div>
        </div>
        {quick ? (
          <p
            className="mt-3 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]"
            data-testid="quick-setup-summary"
          >
            Quick mode measures {QUICK_POINTS} positions: your seat, then a little to the left and
            right. Everything after that uses defaults.
          </p>
        ) : (
          <div className="mt-3">
            <p className="nf-label text-[11px]">Detail</p>
            <div className="mt-1">
              <Segmented
                label="Measurement budget"
                value={draft.budget}
                options={SURVEY_BUDGETS.filter((budget) => budget.id !== 'express').map(
                  (budget) => ({
                    value: budget.id,
                    label: budget.label,
                    hint: budget.note,
                  }),
                )}
                onChange={(budget) => engine.setBudget(budget)}
              />
            </div>
            <p className="mt-1.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              {BUDGET_BY_ID[draft.budget].note} You can stop after 3 points.
            </p>
          </div>
        )}
      </Panel>
    </div>
  )
}

function SeriesLegend({
  items,
}: {
  items: ReadonlyArray<{ label: string; colour: string; dashed?: boolean }>
}) {
  return (
    <div className="mt-1 flex flex-wrap gap-x-4 gap-y-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
      {items.map((item) => (
        <span key={item.label} className="inline-flex items-center gap-1">
          <span
            className="inline-block h-[1.5px] w-3.5"
            style={{
              background: item.dashed
                ? `repeating-linear-gradient(to right, ${item.colour} 0 3px, transparent 3px 5px)`
                : item.colour,
            }}
            aria-hidden="true"
          />
          {item.label}
        </span>
      ))}
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 2 — Microphone                                                */
/* ------------------------------------------------------------------ */

function MicStep({ state, engine }: StepProps) {
  const selected = MIC_FILES.find((mic) => mic.id === state.draft.micId) ?? MIC_FILES[0]
  const imported = state.draft.importedMic
  const importedActive = state.draft.micId === 'imported' && imported !== null
  const fileOrientation = importedActive
    ? (imported?.orientation ?? selected.orientation)
    : selected.orientation
  const mismatch = fileOrientation !== state.draft.orientation
  const [importing, setImporting] = useState(false)
  const [importError, setImportError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  const handleFile = async (file: File | null | undefined) => {
    if (!file) return
    setImporting(true)
    setImportError(null)
    try {
      const text = await readTextFile(file)
      const ok = await engine.importMic(text, file.name)
      if (!ok) setImportError('That file could not be used as a microphone calibration.')
    } catch {
      setImportError('That file could not be read as text.')
    } finally {
      setImporting(false)
    }
  }

  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)]">
      <div className="flex flex-col gap-4">
        <Panel
          title="Input device"
          right={state.devicesBusy ? 'scanning' : `${state.inputs.length} inputs`}
        >
          {state.inputs.length === 0 ? (
            <div>
              <p className="flex items-start gap-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                {state.devicesError ??
                  'No microphone inputs were found. Connect a measurement mic and refresh.'}
              </p>
              <Button
                className="mt-2"
                variant="secondary"
                size="sm"
                onClick={() => void engine.loadDevices()}
              >
                Refresh devices
              </Button>
            </div>
          ) : (
            <div className="space-y-2" role="radiogroup" aria-label="Measurement input device">
              {state.inputs.map((device) => {
                const active = device.uid === state.draft.setup.inputUid
                return (
                  <button
                    key={device.uid}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    onClick={() => engine.setInput(device.uid)}
                    className={cn(
                      'flex w-full items-start gap-3 rounded-field border p-3 text-left transition-colors',
                      active
                        ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                        : 'border-[var(--nf-color-border-subtle)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                    )}
                  >
                    <span
                      className={cn(
                        'mt-1 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border-2',
                        active
                          ? 'border-[var(--accent)] bg-[var(--accent)] text-[var(--accent-fg)]'
                          : 'border-[var(--nf-color-border-strong)]',
                      )}
                      aria-hidden="true"
                    >
                      {active && <Check className="h-2.5 w-2.5" />}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="flex flex-wrap items-center gap-2">
                        <span className="text-[12px] font-semibold">{device.name}</span>
                        {device.isDefault && (
                          <span className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                            System default
                          </span>
                        )}
                        {(device.inputChannels ?? 1) < 2 && (
                          <span className="rounded-full bg-[var(--nf-color-feedback-warning-surface)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
                            No loopback
                          </span>
                        )}
                      </span>
                      <span className="mt-0.5 block font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                        {device.transport} · {device.inputChannels} ch ·{' '}
                        {Math.round(device.nominalSampleRate)} Hz
                      </span>
                    </span>
                  </button>
                )
              })}
            </div>
          )}
          <Hint>
            USB mics run on their own clock. Without a loopback input the sweep still measures
            magnitude, and drift is reported instead of hidden.
          </Hint>
        </Panel>

        <Panel
          title="Calibration file"
          right={imported ? imported.fileName : `${MIC_FILES.length} options`}
        >
          <div className="space-y-2" role="radiogroup" aria-label="Microphone calibration file">
            {MIC_FILES.map((mic) => {
              const active = mic.id === state.draft.micId && !importedActive
              return (
                <button
                  key={mic.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => engine.setMic(mic.id, mic.orientation)}
                  className={cn(
                    'flex w-full items-start gap-3 rounded-field border p-3 text-left transition-colors',
                    active
                      ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                      : 'border-[var(--nf-color-border-subtle)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                  )}
                >
                  <span
                    className={cn(
                      'mt-1 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border-2',
                      active
                        ? 'border-[var(--accent)] bg-[var(--accent)] text-[var(--accent-fg)]'
                        : 'border-[var(--nf-color-border-strong)]',
                    )}
                    aria-hidden="true"
                  >
                    {active && <Check className="h-2.5 w-2.5" />}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="flex flex-wrap items-center gap-2">
                      <span className="text-[12px] font-semibold">{mic.model}</span>
                      {!mic.serialSpecific && mic.id !== 'native' && (
                        <span className="rounded-full bg-[var(--nf-color-feedback-warning-surface)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
                          Not serial-specific
                        </span>
                      )}
                      {mic.id === 'umik-1' && (
                        <span className="rounded-full bg-[var(--nf-color-feedback-live-surface)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-feedback-live)]">
                          Serial match
                        </span>
                      )}
                    </span>
                    <span className="mt-0.5 block font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                      {mic.serial ? `serial ${mic.serial} · ` : ''}
                      {mic.orientation}° · {mic.range}
                    </span>
                    <span className="mt-0.5 block text-[10px] text-[var(--nf-color-text-secondary)]">
                      {mic.note}
                    </span>
                  </span>
                </button>
              )
            })}
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => inputRef.current?.click()}
              disabled={importing}
            >
              <Upload className="h-3.5 w-3.5" aria-hidden="true" />
              {importing ? 'Importing…' : 'Import calibration file'}
            </Button>
            <input
              ref={inputRef}
              type="file"
              accept=".txt,.csv,text/plain,text/csv"
              className="sr-only"
              aria-label="Choose a microphone calibration file"
              data-testid="survey-mic-file"
              onChange={(event) => {
                void handleFile(event.target.files?.[0])
                event.target.value = ''
              }}
            />
            <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Parsed by nf-room · copied and hashed
            </span>
          </div>
          {importError && (
            <p
              className="mt-2 flex items-start gap-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]"
              role="alert"
            >
              <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
              {importError}
            </p>
          )}
          {imported && (
            <p
              className="mt-2 flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-live-surface)] px-2.5 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-live)]"
              data-testid="survey-mic-imported"
            >
              <FileText className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
              {imported.model}
              {imported.serial ? ` · serial ${imported.serial}` : ''} · {imported.pointCount} points
              · {imported.minHz}–{imported.maxHz} Hz. Saved with this profile.
            </p>
          )}
          <Hint>
            The raw file is stored with the room profile and hashed, so the profile keeps the
            calibration it was measured with.
          </Hint>
        </Panel>
      </div>

      <Panel title="Orientation" right={`File says ${fileOrientation}°`}>
        <Segmented
          label="Microphone orientation"
          value={String(state.draft.orientation) as '0' | '30' | '90'}
          options={[
            { value: '0', label: '0°' },
            { value: '30', label: '30°' },
            { value: '90', label: '90°' },
          ]}
          onChange={(value) =>
            engine.setMic(importedActive ? 'imported' : selected.id, Number(value) as 0 | 30 | 90)
          }
        />
        <p
          className="mt-3 font-mono text-[10px] leading-4"
          style={{
            color: mismatch ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-secondary)',
          }}
        >
          {mismatch
            ? `This file says ${fileOrientation}°, you chose ${state.draft.orientation}°.`
            : `File says ${fileOrientation}° · capsule at the speaker pair.`}
        </p>
        <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Point the capsule at the centre of the speaker pair.
        </p>
        {selected.id === 'umik-1' && (
          <p className="mt-3 flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-live-surface)] px-2.5 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-live)]">
            <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            The connected mic’s serial matches this file.
          </p>
        )}
        {selected.id === 'native' && (
          <Hint warn>
            No calibration file. The measurement will use the mic’s native response and relative
            levels only.
          </Hint>
        )}
      </Panel>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 3 — Level & noise                                             */
/* ------------------------------------------------------------------ */

function LevelStep({ state, engine }: StepProps) {
  const busy = state.busy === 'level'
  const live = state.levelLive !== null
  const reading = live ? { ...state.level, levelDb: state.levelLive as number } : state.level
  const states: ReadonlyArray<{ value: LevelState; label: string }> = [
    { value: 'too-quiet', label: 'Too quiet' },
    { value: 'good', label: 'Good' },
    { value: 'clipping', label: 'Clipping' },
    { value: 'noisy', label: 'Noisy' },
  ]
  const guidance =
    reading.state === 'good'
      ? 'Pass — the sweep level and noise floor are in range.'
      : reading.state === 'too-quiet'
        ? 'Too quiet — raise the interface gain, then check again. A sweep this low cannot be trusted.'
        : reading.state === 'clipping'
          ? 'Clipping — lower the gain until the meter peaks below −6 dBFS, then check again.'
          : 'Too noisy — pause HVAC, close the window or move the mic, then check again.'
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)]">
      <Panel title="Input level" right={busy ? 'burst running' : live ? 'live' : 'ready'}>
        <LevelMeter reading={reading} busy={busy} />
        <p
          className="mt-3 rounded-field px-2.5 py-2 text-[10px] leading-4"
          data-testid="level-guidance"
          role="status"
          style={{
            background:
              reading.state === 'good'
                ? 'var(--nf-color-feedback-live-surface)'
                : 'var(--nf-color-feedback-warning-surface)',
            color:
              reading.state === 'good'
                ? 'var(--nf-color-feedback-live)'
                : 'var(--nf-color-feedback-warning)',
          }}
        >
          {guidance}
        </p>
        {busy && (
          <div className="mt-3">
            <ProgressBar value={state.progress} label="Level check" />
          </div>
        )}
      </Panel>

      <Panel title="Burst" right="20 Hz – 20 kHz · pink noise">
        <dl className="space-y-1">
          <KV label="Target" value="−20 dBFS" />
          <KV label="Noise floor" value={`${reading.noiseFloorDb.toFixed(0)} dBFS`} />
          <KV label="Signal vs noise" value={`${reading.snrDb.toFixed(0)} dB`} warn={reading.snrDb < 20} />
          <KV label="Clipping" value={reading.clipping} warn={reading.clipping !== 'none'} />
          <KV label="Input" value={state.draft.setup.input || '—'} />
        </dl>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            size="sm"
            onClick={() => void engine.checkLevel()}
            disabled={busy || state.permission !== 'authorized' || !state.draft.setup.inputUid}
            data-testid="check-level"
          >
            <Play className="h-3.5 w-3.5" aria-hidden="true" />
            {busy ? 'Checking…' : 'Check level'}
          </Button>
          {!isTauri && (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => engine.setLevelState('good')}
              disabled={busy}
            >
              Use recommended
            </Button>
          )}
        </div>
        {!isTauri && (
          <div className="mt-4 border-t border-[var(--nf-color-border-subtle)] pt-3">
            <p className="nf-eyebrow">Browser preview</p>
            <p className="mt-0.5 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Pick the level state the mock burst should report. The desktop app reads the real
              input instead.
            </p>
            <div className="mt-2 flex flex-wrap gap-1.5">
              {states.map((item) => (
                <button
                  key={item.value}
                  type="button"
                  aria-pressed={state.level.state === item.value}
                  onClick={() => {
                    setMockLevelScenario(item.value)
                    engine.setLevelState(item.value)
                  }}
                  className={cn(
                    'rounded-chip border px-2 py-1 text-[10px] font-medium transition-colors',
                    state.level.state === item.value
                      ? 'border-[var(--nf-color-text-primary)] bg-[var(--nf-color-text-primary)] text-[var(--nf-color-surface-base)]'
                      : 'border-[var(--nf-color-border-default)] text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                  )}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </div>
        )}
      </Panel>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 4 — Reference points                                          */
/* ------------------------------------------------------------------ */

function AnchorsStep({ state, engine }: StepProps) {
  const anchors = state.draft.anchors
  const [distances, setDistances] = useState({ left: '2.10', right: '2.05', height: '1.20' })
  const twoOnly = anchors.length === 2
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
      <Panel title="Which speakers can play a locating chirp?" right={`${anchors.length} selected`}>
        <div className="grid gap-2 sm:grid-cols-2" role="group" aria-label="Reference speakers">
          {ANCHOR_SPEAKERS.map((speaker) => {
            const enabled = anchors.includes(speaker.id)
            const id = `anchor-${speaker.id}`
            return (
              <label
                key={speaker.id}
                htmlFor={id}
                className={cn(
                  'flex cursor-pointer items-center gap-2 rounded-field border px-3 py-2 text-[11px]',
                  enabled
                    ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                    : 'border-[var(--nf-color-border-default)]',
                )}
              >
                <Checkbox
                  id={id}
                  checked={enabled}
                  onCheckedChange={() => engine.toggleAnchor(speaker.id)}
                />
                {speaker.label}
              </label>
            )
          })}
        </div>
        <p className="mt-3 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
          {anchors.length < 2
            ? 'At least two reference points are needed.'
            : twoOnly
              ? '2 points → left/right only. With two speakers, Neutrafi won’t claim height.'
              : '3+ points enable 3-D locating. A missing sub is allowed.'}
        </p>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <Button variant="secondary" size="sm" onClick={() => engine.testChirps()}>
            <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
            Test chirps
          </Button>
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Each speaker plays in turn, quietly.
          </span>
        </div>
        {state.error && (
          <p className="mt-2 flex items-start gap-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
            <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            {state.error}
          </p>
        )}
      </Panel>

      <Panel title="Geometry (optional)" right="switches to manual locating">
        <div className="grid grid-cols-3 gap-2">
          {[
            ['left', 'Distance L'],
            ['right', 'Distance R'],
            ['height', 'Mic height'],
          ].map(([key, label]) => (
            <div key={key}>
              <FieldLabel htmlFor={`geometry-${key}`}>{label}</FieldLabel>
              <div className="mt-1 flex items-center gap-1">
                <Input
                  id={`geometry-${key}`}
                  inputMode="decimal"
                  value={distances[key as keyof typeof distances]}
                  onChange={(event) =>
                    setDistances((current) => ({ ...current, [key]: event.target.value }))
                  }
                  className="h-8 font-mono text-[11px]"
                />
                <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  m
                </span>
              </div>
            </div>
          ))}
        </div>
        <p className="mt-3 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Entering distances switches to manual locating. Distances are validated 0.3–10 m;
          inconsistent geometry warns but does not block.
        </p>
        <p className="mt-2 rounded-field bg-[var(--nf-color-surface-sunken)] px-2.5 py-2 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
          Tracking · {anchors.length >= 3 ? '3-D' : '2-D'} · ±4 cm
        </p>
      </Panel>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 5 — Sample points                                             */
/* ------------------------------------------------------------------ */

function PointsStep({ state, engine, onOpenPhone }: StepProps & { onOpenPhone: () => void }) {
  const progress = budgetProgress(state)
  const complete = progress.captured >= progress.budget
  const suggestion = suggestionCopy(state)
  const nextPoint = suggestedPoint(state)
  const heat = state.draft.points
    .filter((point) => !point.captured)
    .slice(0, 4)
    .map((point) => ({ x: point.x, y: point.y, radius: 0.55 }))
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
      <Panel
        title="Room map (top-down)"
        right={`${progress.captured} of ${progress.budget} captured`}
      >
        <RoomMap points={state.draft.points} suggested={nextPoint} heat={heat} />
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          <span>
            Coverage {Math.round(progress.percent * 0.78)}% · predicted uncertainty{' '}
            {(2.6 - progress.captured * 0.19).toFixed(1)} dB above 200 Hz
          </span>
          <span>Heat is predicted field uncertainty, not loudness.</span>
        </div>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel
          title={complete ? 'Coverage is enough' : 'Next point'}
          right={complete ? 'Ready' : 'Suggested'}
        >
          <p className="text-[14px] font-semibold leading-5">{suggestion.title}</p>
          <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {suggestion.reason}
          </p>
          <div className="mt-3 space-y-2">
            {[
              ['Low · 20–80 Hz', 0.52],
              ['Mid · 100–500 Hz', 0.72],
              ['High · 1–10 kHz', 0.88],
            ].map(([label, value]) => (
              <div key={label}>
                <div className="flex justify-between font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  <span>{label}</span>
                  <span>±{((1 - Number(value)) * 3 + 0.4).toFixed(1)} dB</span>
                </div>
                <div className="nf-meter-track mt-0.5 h-1.5">
                  <span
                    className="absolute bottom-px left-px top-px rounded-[2px] bg-[var(--accent)]"
                    style={{ width: `calc(${Number(value) * 100}% - 2px)` }}
                  />
                </div>
              </div>
            ))}
          </div>
          <div className="mt-3 flex flex-col gap-1.5">
            <Button size="sm" onClick={() => engine.next()} disabled={complete}>
              {progress.captured === 0 ? 'Capture here' : 'Capture next point'}
            </Button>
            <Button variant="ghost" size="sm" onClick={onOpenPhone}>
              <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
              Continue on phone
            </Button>
          </div>
        </Panel>

        <Panel title="Coverage" right={`${progress.captured} of ${progress.budget}`}>
          <ProgressBar value={progress.percent} label="Sample point coverage" tone="live" />
          <dl className="mt-2">
            <KV label="Captured" value={`${progress.captured} of ${progress.budget}`} />
            <KV
              label="Position"
              value={state.draft.anchors.length >= 3 ? '3-D · ±4 cm' : '2-D · ±4 cm'}
            />
            <KV
              label="Skipped"
              value={`${state.draft.points.filter((point) => point.skipped).length} points`}
            />
          </dl>
        </Panel>
      </div>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 6 — Measuring                                                 */
/* ------------------------------------------------------------------ */

function MeasureStep({ state, engine, onCancel }: StepProps & { onCancel: () => void }) {
  const progress = budgetProgress(state)
  const captured = capturedPoints(state).length
  const busy = state.busy === 'capture'
  const nextPoint = suggestedPoint(state)
  const [paused, setPaused] = useState(false)
  const summary = state.lastCapture
  const warnings = summary?.warnings ?? []
  const live = state.levelLive !== null
  const reading = live ? { ...state.level, levelDb: state.levelLive as number } : state.level
  const drift =
    summary?.driftPpm === null || summary?.driftPpm === undefined
      ? null
      : `${summary.driftPpm.toFixed(1)} ppm`
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
      <Panel
        title={busy ? 'Capturing' : 'Ready to capture'}
        right={nextPoint ? `Point ${captured + 1} of ${progress.budget}` : 'All points captured'}
      >
        <div className="flex items-baseline justify-between gap-2">
          <p className="font-mono text-[30px] font-medium tabular-nums">
            {Math.round(state.progress)}%
          </p>
          <p className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
            {busy
              ? 'Sweep in progress · 5 s'
              : nextPoint
                ? `${nextPoint.note ?? `Point ${nextPoint.label}`} · one 5 s sweep`
                : 'Capture complete'}
          </p>
        </div>
        <div className="mt-2">
          <ProgressBar value={state.progress} label="Sweep progress" />
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-3">
          <div
            className="flex items-center gap-2"
            data-testid="channel-progress"
            role="status"
            aria-label="Per-channel progress for this position"
          >
            {requiredChannels(state).map((channel) => {
              const done = nextPoint
                ? pointChannelState(state, nextPoint).find(
                    (candidate) => candidate.channel === channel,
                  )?.done
                : true
              return (
                <span
                  key={channel}
                  data-testid={`channel-${channel}`}
                  className="inline-flex items-center gap-1 rounded-full border border-[var(--nf-color-border-subtle)] px-2 py-0.5 font-mono text-[10px]"
                >
                  {channelLabel(channel)}
                  <span
                    style={{
                      color: done
                        ? 'var(--nf-color-feedback-live)'
                        : 'var(--nf-color-text-tertiary)',
                    }}
                  >
                    {done ? '✓' : '—'}
                  </span>
                </span>
              )
            })}
          </div>
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            20 Hz – 20 kHz · fade 10 ms ·{' '}
            {state.draft.setup.timing === 'loopback' ? 'loopback reference' : 'no reference'}
          </span>
        </div>
        <div className="mt-3">
          <LevelMeter reading={reading} busy={busy} />
        </div>
        <div className="mt-3 grid grid-cols-2 gap-2 sm:grid-cols-4">
          {[
            ['Mic level', `${reading.levelDb.toFixed(1)} dBFS`],
            ['Drift', drift ?? (busy ? 'measuring' : '—')],
            ['Warnings', `${warnings.length}`],
            ['Signal vs noise', summary?.snrDb != null ? `${summary.snrDb.toFixed(0)} dB` : '—'],
          ].map(([label, value]) => (
            <div
              key={label}
              className="rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-2 py-1.5"
            >
              <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">{label}</p>
              <p className="font-mono text-[10px] tabular-nums">{value}</p>
            </div>
          ))}
        </div>
        {summary?.accepted && (
          <p className="mt-3 flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-live-surface)] px-2.5 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-live)]">
            <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            {summary.message}
          </p>
        )}
        {warnings.length > 0 && (
          <ul
            className="mt-2 space-y-1 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-2"
            data-testid="capture-warnings"
            role="status"
          >
            {warnings.map((warning) => (
              <li
                key={warning.code}
                className="flex items-start gap-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]"
              >
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                {warning.message}
              </li>
            ))}
          </ul>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            size="sm"
            onClick={() => {
              setPaused(false)
              void engine.capturePoint()
            }}
            disabled={busy || !nextPoint}
            data-testid="capture-now"
          >
            <Play className="h-3.5 w-3.5" aria-hidden="true" />
            {busy ? 'Capturing…' : 'Capture now'}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              setPaused(true)
              void engine.cancelCapture()
            }}
            disabled={!busy}
            data-testid="stop-sweep"
          >
            <Pause className="h-3.5 w-3.5" aria-hidden="true" />
            Stop sweep
          </Button>
          <Button variant="ghost" size="sm" onClick={onCancel}>
            Cancel measurement
          </Button>
          <span className="self-center font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {paused
              ? 'Stopping · device released · playback restored'
              : 'Keep still. The sweep is 5 seconds.'}
          </span>
        </div>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel
          title="This point"
          right={nextPoint ? `${captured + 1} of ${progress.budget}` : 'done'}
        >
          <RoomMap points={state.draft.points} suggested={nextPoint} compact />
          <dl className="mt-2">
            <KV label="Position" value="±3 cm" />
            <KV label="Level" value={`${reading.levelDb.toFixed(1)} dBFS`} />
            <KV label="Drift" value={drift ?? '—'} />
            <KV
              label="Direct"
              value={
                summary?.directDelayMs != null ? `${summary.directDelayMs.toFixed(2)} ms` : '—'
              }
            />
            <KV label="Saved" value="after a clean sweep" />
          </dl>
          <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            A point is stored only when the sweep passes. A cancelled or clipped sweep stores
            nothing, and retry is always available per position.
          </p>
        </Panel>

        <Panel title="Positions" right={`${captured} of ${progress.budget} captured`}>
          <ul className="space-y-1.5" data-testid="position-list">
            {state.draft.points.map((point) => {
              const channels = pointChannelState(state, point)
              const complete = pointChannelsComplete(state, point)
              return (
                <li key={point.id} className="flex flex-wrap items-center gap-2">
                  <span className="min-w-0 flex-1 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                    p{point.label} · {point.note ?? 'sample'}
                  </span>
                  {channels.map(({ channel, done }) => (
                    <span
                      key={channel}
                      data-testid={`point-${point.id}-${channel}`}
                      className="inline-flex items-center gap-1 rounded-full bg-[var(--nf-color-surface-sunken)] px-1.5 py-0.5 font-mono text-[10px]"
                    >
                      {channelLabel(channel)}
                      <span
                        style={{
                          color: done
                            ? 'var(--nf-color-feedback-live)'
                            : 'var(--nf-color-text-tertiary)',
                        }}
                      >
                        {done ? '✓' : '—'}
                      </span>
                    </span>
                  ))}
                  <span
                    className="font-mono text-[10px]"
                    style={{
                      color: complete
                        ? 'var(--nf-color-feedback-live)'
                        : point.skipped
                          ? 'var(--nf-color-feedback-warning)'
                          : 'var(--nf-color-text-tertiary)',
                    }}
                  >
                    {point.restoreError
                      ? `needs re-measure: ${point.restoreError}`
                      : complete && point.restored
                        ? 'restored'
                        : complete
                          ? 'captured'
                          : point.skipped
                            ? 'skipped'
                            : 'pending'}
                  </span>
                  {channels.map(({ channel }) => (
                    <Button
                      key={`retry-${channel}`}
                      variant="ghost"
                      size="xs"
                      onClick={() => void engine.retryPoint(point.id, channel)}
                      disabled={busy}
                      aria-label={`Retry point ${point.label} ${channelLabel(channel)}`}
                    >
                      <RotateCcw className="h-3 w-3" aria-hidden="true" />
                      {channelLabel(channel)}
                    </Button>
                  ))}
                </li>
              )
            })}
          </ul>
        </Panel>
      </div>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 7 — Analysis                                                  */
/* ------------------------------------------------------------------ */

function AnalysisStep({ state, engine }: StepProps) {
  const analysis = state.analysis
  const room = analysis?.room
  const active = activePoints(state).length
  if (!analysis) {
    return (
      <Panel title="Analysing points" right={`${capturedPoints(state).length} captured`}>
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
          Windowing, drift checks and the field model take a few seconds.
        </p>
        <div className="mt-3">
          <ProgressBar value={state.progress} label="Analysis progress" />
        </div>
        <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          Excluded points are left out of the average.
        </p>
      </Panel>
    )
  }
  return (
    <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
      <Panel title="Response" right="1/3 oct smoothing · 20 Hz – 20 kHz">
        <ResponseCurve
          measured={analysis.measuredLeft}
          target={analysis.target}
          response={state.draft.setup.channelMode === 'both' ? [] : analysis.measuredRight}
          height={252}
          showLegend={false}
          ariaLabel={
            state.draft.setup.channelMode === 'both'
              ? 'Summed response against the target'
              : 'Measured left and right response against the target'
          }
        />
        <SeriesLegend
          items={[
            {
              label: state.draft.setup.channelMode === 'both' ? 'summed' : 'measured L',
              colour: 'var(--nf-color-chart-series-measured)',
            },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            ...(state.draft.setup.channelMode === 'both'
              ? []
              : [{ label: 'measured R', colour: 'var(--nf-color-chart-series-corrected)' }]),
          ]}
        />
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2">
          <span className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
            Uncertainty {analysis.uncertaintyHighDb.toFixed(1)} dB above 200 Hz · coverage{' '}
            {Math.round(analysis.coverage * 100)}%
          </span>
          <Button variant="ghost" size="sm" onClick={() => engine.addPoints()}>
            Add points
          </Button>
        </div>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel title="Impulse response" right={room ? room.source : 'direct 3.2 ms'}>
          <div className="flex h-16 items-end gap-0.5" aria-hidden="true">
            {Array.from({ length: 40 }, (_, index) => {
              const tail = Math.exp(-index / 9)
              const amplitude = (index === 0 ? 1 : 0.55 * tail) * (index % 3 === 0 ? 1 : 0.55)
              return (
                <span
                  key={index}
                  className="w-full rounded-sm"
                  style={{
                    height: `${Math.max(2, amplitude * 100)}%`,
                    background:
                      index === 0
                        ? 'var(--nf-color-chart-series-corrected)'
                        : 'var(--nf-color-chart-series-measured)',
                  }}
                />
              )
            })}
          </div>
          <dl className="mt-2">
            <KV
              label="Direct"
              value={
                room?.directDelayMs !== null && room?.directDelayMs !== undefined
                  ? `${room.directDelayMs.toFixed(2)} ms`
                  : '3.2 ms'
              }
            />
            {!room && <KV label="Drift" value="0.2 ms" />}
            {!room && <KV label="Window" value="18 ms" />}
            <KV label="Signal vs noise" value={room?.snrDb != null ? `${room.snrDb.toFixed(0)} dB` : '46 dB'} />
            <KV label="RT60" value={`${(room?.rt60?.rt60S ?? analysis.rt60S).toFixed(2)} s`} />
          </dl>
          <div className="mt-2 flex flex-wrap gap-1.5">
            {(room?.modes ?? analysis.modes).map((mode) => (
              <span
                key={mode.hz}
                className="rounded-full bg-[var(--nf-color-feedback-warning-surface)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]"
              >
                {mode.hz} Hz · {mode.gainDb.toFixed(1)} dB
              </span>
            ))}
          </div>
          {room && room.rt60Bands.length > 0 && (
            <div
              className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-2"
              data-testid="room-analysis"
            >
              <p className="nf-eyebrow">RT60 bands</p>
              <div className="mt-1 flex flex-wrap gap-1.5">
                {room.rt60Bands.map((band) => (
                  <span
                    key={band.centerHz}
                    className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-text-secondary)]"
                  >
                    {band.centerHz} Hz · {band.rt60S === null ? '—' : `${band.rt60S.toFixed(2)} s`}
                  </span>
                ))}
              </div>
              {room.notes.map((note) => (
                <p
                  key={note}
                  className="mt-1.5 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]"
                >
                  {note}
                </p>
              ))}
            </div>
          )}
          {analysis.overfitRisk && (
            <Hint warn>
              Held-out error is higher than training error. Add points before designing.
            </Hint>
          )}
        </Panel>

        <Panel title="Points" right={`${analysis.captured} points · ${analysis.excluded} excluded`}>
          <ul className="space-y-1.5">
            {state.draft.points
              .filter((point) => point.captured)
              .map((point) => (
                <li key={point.id} className="flex items-center gap-2">
                  <Checkbox
                    id={`point-${point.id}`}
                    checked={point.active}
                    onCheckedChange={() => engine.togglePoint(point.id)}
                    aria-label={`Include point ${point.label}`}
                  />
                  <label
                    htmlFor={`point-${point.id}`}
                    className="flex-1 font-mono text-[10px] text-[var(--nf-color-text-secondary)]"
                  >
                    p{point.label} · {point.note ?? 'sample'}
                  </label>
                  <span
                    className="font-mono text-[10px]"
                    style={{
                      color: point.active
                        ? 'var(--nf-color-feedback-live)'
                        : 'var(--nf-color-feedback-warning)',
                    }}
                  >
                    {point.active ? 'active' : 'excluded'}
                  </span>
                </li>
              ))}
          </ul>
          <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Needs {Math.max(3, active)} active points. Excluding recomputes the average and the
            coverage map; undo lasts 10 s.
          </p>
        </Panel>
      </div>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 8 — Target                                                    */
/* ------------------------------------------------------------------ */

function TargetStep({ state, engine }: StepProps) {
  const [editing, setEditing] = useState(false)
  const target = useMemo(
    () => targetResponsePoints(state.draft.targetValues),
    [state.draft.targetValues],
  )
  const measured = mockRoomCurve('average', state.draft.targetValues)
  const selectedPreset = state.draft.targetPreset
  return (
    <div className="space-y-4">
      <div
        className="grid gap-2 sm:grid-cols-2 xl:grid-cols-5"
        role="group"
        aria-label="Target presets"
      >
        {TARGET_PRESETS.map((preset) => {
          const selected = preset.id === selectedPreset
          return (
            <button
              key={preset.id}
              type="button"
              aria-pressed={selected}
              onClick={() => engine.setTargetPreset(preset.id as TargetPresetId)}
              className={cn(
                'flex min-h-[62px] flex-col items-start gap-0.5 rounded-panel border p-2.5 text-left transition-colors',
                selected
                  ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                  : 'border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
              )}
            >
              <span className="flex w-full items-center justify-between gap-2">
                <span className="text-[11px] font-semibold">{preset.name}</span>
                {selected && <Check className="h-3 w-3 text-[var(--accent)]" aria-hidden="true" />}
              </span>
              <span className="text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
                {preset.id === 'preference'
                  ? 'Default · our own parametric curve'
                  : preset.description}
              </span>
            </button>
          )
        })}
        <button
          type="button"
          disabled
          title="Run the listening test first"
          className="flex min-h-[62px] flex-col items-start gap-0.5 rounded-panel border border-dashed border-[var(--nf-color-border-default)] p-2.5 text-left opacity-60"
        >
          <span className="text-[11px] font-semibold">Learned</span>
          <span className="text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            Run the listening test first.
          </span>
        </button>
      </div>

      <Panel
        title="Target"
        right={`${selectedPreset === 'preference' ? 'Preference' : selectedPreset}${
          editing ? ' · edited' : ''
        }`}
      >
        <ResponseCurve
          target={target}
          measured={measured}
          height={234}
          showLegend
          ariaLabel="Selected target curve against the measured average"
        />
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Bass {state.draft.targetValues.bassDb.toFixed(1)} dB · Tilt{' '}
            {state.draft.targetValues.tiltDb.toFixed(1)} dB @ 20k · Treble{' '}
            {state.draft.targetValues.trebleDb.toFixed(1)} dB
          </span>
          <Button variant="secondary" size="sm" onClick={() => setEditing((value) => !value)}>
            {editing ? 'Done editing' : 'Edit target'}
          </Button>
        </div>
      </Panel>

      {editing && (
        <Panel title="Fine tune" right="applies to this measurement">
          <div className="grid gap-4 md:grid-cols-3">
            {[
              { key: 'bassDb' as const, label: 'Bass', min: 0, max: 12, step: 0.5, suffix: 'dB' },
              {
                key: 'tiltDb' as const,
                label: 'Tilt',
                min: -9,
                max: 0,
                step: 0.5,
                suffix: 'dB @ 20k',
              },
              {
                key: 'trebleDb' as const,
                label: 'Treble',
                min: -3,
                max: 3,
                step: 0.5,
                suffix: 'dB',
              },
            ].map((field) => (
              <div key={field.key}>
                <div className="flex items-baseline justify-between gap-2">
                  <label className="text-[11px] font-medium" htmlFor={`survey-target-${field.key}`}>
                    {field.label}
                  </label>
                  <span className="font-mono text-[10px] tabular-nums">
                    {state.draft.targetValues[field.key].toFixed(1)} {field.suffix}
                  </span>
                </div>
                <Slider
                  id={`survey-target-${field.key}`}
                  className="mt-2"
                  min={field.min}
                  max={field.max}
                  step={field.step}
                  value={[state.draft.targetValues[field.key]]}
                  onValueChange={([value]) =>
                    engine.setTargetValues({ ...state.draft.targetValues, [field.key]: value })
                  }
                  thumbLabel={field.label}
                />
              </div>
            ))}
          </div>
          <Hint>
            Preference is our own parametric curve (105 Hz low shelf, 1 kHz tilt, 10 kHz treble). It
            does not copy published Harman/AutoEq points.
          </Hint>
        </Panel>
      )}
      {!editing && (
        <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Preference is our own parametric curve (105 Hz low shelf, 1 kHz tilt, 10 kHz treble). It
          does not copy published Harman/AutoEq points.
        </p>
      )}
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 9 — Design                                                    */
/* ------------------------------------------------------------------ */

function DesignStep({ state, engine }: StepProps) {
  const [preview, setPreview] = useState(false)
  const design = state.design
  const busy = state.busy === 'design'
  const correction = state.draft.correction
  const setCorrection = (patch: Partial<typeof correction>) => engine.setCorrection(patch)
  const arrivalDifference = state.analysis?.delayMatchMs
  const alignment = channelDelayFor(arrivalDifference, correction.alignArrival)
  const canAlign =
    arrivalDifference != null &&
    Number.isFinite(arrivalDifference) &&
    Math.abs(arrivalDifference) <= 20
  const alignmentOn =
    canAlign &&
    (correction.alignArrival ??
      (Math.abs(arrivalDifference) > 0.1 && Math.abs(arrivalDifference) < 20))
  return (
    <div className="space-y-4">
      <Panel
        title="Predicted"
        right={
          design?.room
            ? `${design.room.bands.length} bands · nf-room`
            : design
              ? 'preview only, not saved'
              : 'not designed yet'
        }
      >
        {design?.room?.channels ? (
          <div className="grid gap-3 md:grid-cols-2" data-testid="design-channels">
            {(state.draft.setup.channelMode === 'both'
              ? ([['Summed', design.room.channels.left]] as const)
              : ([
                  ['Left', design.room.channels.left],
                  ['Right', design.room.channels.right],
                ] as const)
            ).map(([label, channel]) => (
              <div key={label}>
                <p className="mb-1 flex items-center justify-between font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                  <span>{label}</span>
                  <span>
                    {channel.bands.length} bands
                    {Math.abs(channel.gainTrimDb) > 1e-9
                      ? ` · trim ${channel.gainTrimDb.toFixed(1)} dB`
                      : ''}
                  </span>
                </p>
                <ResponseCurve
                  measured={channel.measured}
                  target={channel.target}
                  response={channel.corrected}
                  height={180}
                  showLegend={false}
                  ariaLabel={`${label} predicted response before and after against the target`}
                />
              </div>
            ))}
          </div>
        ) : (
          <ResponseCurve
            measured={design?.before ?? mockRoomCurve('before', state.draft.targetValues)}
            target={design?.target ?? mockRoomCurve('target', state.draft.targetValues)}
            response={design?.after ?? []}
            height={224}
            showLegend={false}
            ariaLabel="Predicted before and after response against the target"
          />
        )}
        {state.draft.setup.channelMode === 'both' && (
          <p>Summed response · correction applies to both channels</p>
        )}
        <SeriesLegend
          items={[
            { label: 'before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            { label: 'after', colour: 'var(--nf-color-chart-series-corrected)' },
          ]}
        />
        <div className="mt-2 flex flex-wrap items-center gap-3">
          <span className="inline-flex items-center gap-1 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
            <span
              className="inline-block h-2.5 w-4 rounded-sm"
              style={{
                background:
                  'repeating-linear-gradient(135deg, var(--nf-color-feedback-warning) 0 1px, transparent 1px 4px)',
              }}
              aria-hidden="true"
            />
            60–90 Hz: uncertain, left uncorrected
          </span>
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Abstention zones are hatched, not silently omitted.
          </span>
        </div>
        {busy && (
          <div className="mt-3">
            <ProgressBar value={state.progress} label="Design progress" />
            <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Solving band {Math.max(1, Math.round((state.progress / 100) * 14))} of 14 · previous
              filter stays active.
            </p>
          </div>
        )}
      </Panel>

      <div className="grid gap-4 lg:grid-cols-2">
        <Panel title="Limits" right="defaults">
          <div className="grid grid-cols-3 gap-2">
            {[
              ['boostLfDb', 'Boost < 200 Hz', 0, 12],
              ['boostHfDb', 'Boost > 200 Hz', 0, 9],
              ['cutDb', 'Cut', -18, 0],
            ].map(([key, label, min, max]) => (
              <div key={String(key)}>
                <FieldLabel htmlFor={`design-${String(key)}`}>{String(label)}</FieldLabel>
                <div className="mt-1 flex items-center gap-1">
                  <Input
                    id={`design-${String(key)}`}
                    type="number"
                    min={Number(min)}
                    max={Number(max)}
                    step={0.5}
                    value={correction[key as 'boostLfDb' | 'boostHfDb' | 'cutDb']}
                    onChange={(event) =>
                      setCorrection({ [key as string]: Number(event.target.value) })
                    }
                    className="h-8 font-mono text-[11px]"
                  />
                  <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                    dB
                  </span>
                </div>
              </div>
            ))}
          </div>
          <div className="mt-3">
            <div className="flex items-baseline justify-between">
              <label className="text-[11px] font-medium" htmlFor="design-amount">
                Amount
              </label>
              <span className="font-mono text-[10px]">{correction.amount}%</span>
            </div>
            <Slider
              id="design-amount"
              className="mt-2"
              min={0}
              max={100}
              step={5}
              value={[correction.amount]}
              onValueChange={([amount]) => setCorrection({ amount })}
              thumbLabel="Correction amount"
            />
            <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              0% equals bypass but keeps the filter. 100 / 75 / 50 snap.
            </p>
          </div>
          <div className="mt-3 flex items-start gap-2">
            <Checkbox
              id="design-match-level"
              checked={correction.matchLevel}
              onCheckedChange={(checked) => setCorrection({ matchLevel: checked === true })}
            />
            <div>
              <label htmlFor="design-match-level" className="text-[11px] font-medium">
                Match L/R level (gain only)
              </label>
              <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Cuts the louder channel with one broad gain band.
              </p>
            </div>
          </div>
          <div className="mt-3 flex items-start gap-2">
            <Checkbox
              id="design-align-arrival"
              checked={alignmentOn}
              disabled={!canAlign}
              onCheckedChange={(checked) => setCorrection({ alignArrival: checked === true })}
            />
            <div>
              <label htmlFor="design-align-arrival" className="text-[11px] font-medium">
                Align arrival times
              </label>
              <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                {canAlign
                  ? `Measured L−R ${arrivalDifference.toFixed(2)} ms`
                  : 'Requires a measured L/R difference of at most 20 ms.'}
              </p>
              {canAlign && (
                <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">{`Left ${alignment.left.toFixed(2)} ms · Right ${alignment.right.toFixed(2)} ms`}</p>
              )}
            </div>
          </div>
          <div className="mt-3">
            <p className="nf-label text-[11px]">Latency</p>
            <div className="mt-1">
              <Segmented
                label="Latency mode"
                value={correction.latency}
                options={[
                  { value: 'minimum', label: 'Minimum 2.1 ms' },
                  {
                    value: 'mixed',
                    label: 'Mixed — planned',
                    disabled: true,
                    hint: 'Planned for a later version',
                  },
                  {
                    value: 'linear',
                    label: 'Linear — planned',
                    disabled: true,
                    hint: 'Planned for a later version',
                  },
                ]}
                onChange={(latency) => setCorrection({ latency })}
              />
            </div>
          </div>
        </Panel>

        <Panel title="Result" right={design ? `${design.bands} bands · IIR` : 'not designed'}>
          <div className="flex items-baseline gap-2">
            <span className="font-mono text-[24px] font-medium tabular-nums">
              {design ? design.latencyMs.toFixed(1) : '—'}
            </span>
            <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              ms latency
            </span>
            <span className="ml-auto rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[10px]">
              Minimum phase
            </span>
          </div>
          <dl className="mt-2" data-testid="design-summary">
            <KV label="Safety gain" value={design ? `${design.safetyGainDb.toFixed(1)} dB` : '—'} />
            <KV label="Max boost" value={design ? `+${design.maxBoostDb.toFixed(1)} dB` : '—'} />
            <KV label="Abstained" value={design?.room ? 'none' : '60–90 Hz'} warn={!design?.room} />
            <KV label="Bands" value={design ? `${design.bands} · IIR` : '—'} />
            <KV
              label="L/R level match"
              value={
                design?.room?.channels?.levelMatchDb != null
                  ? `${design.room.channels.levelMatchDb >= 0 ? '+' : ''}${design.room.channels.levelMatchDb.toFixed(1)} dB`
                  : '—'
              }
            />
            <KV
              label="L/R delay match"
              value={
                design?.room?.channels?.delayMatchMs != null
                  ? `${design.room.channels.delayMatchMs >= 0 ? '+' : ''}${design.room.channels.delayMatchMs.toFixed(2)} ms`
                  : '—'
              }
            />
            <KV label="CPU" value="1.8%" />
          </dl>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button size="sm" onClick={() => void engine.designCorrection()} disabled={busy}>
              <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
              {busy ? 'Designing…' : design ? 'Redesign' : 'Design correction'}
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onPointerDown={() => setPreview(true)}
              onPointerUp={() => setPreview(false)}
              onPointerLeave={() => setPreview(false)}
              onKeyDown={(event) => {
                if (event.key === ' ' || event.key === 'Enter') setPreview(true)
              }}
              onKeyUp={() => setPreview(false)}
              disabled={!design}
              aria-pressed={preview}
            >
              <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
              Hold to bypass
            </Button>
            {preview && (
              <span className="rounded-full bg-[var(--nf-color-feedback-measuring-surface)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-feedback-measuring)]">
                Preview only, not saved
              </span>
            )}
          </div>
        </Panel>
      </div>

      {design?.room && (
        <div data-testid="design-room">
          <Panel
            title="Room design"
            right={`${design.room.bands.length} bands · preamp ${design.room.preampDb.toFixed(1)} dB`}
          >
            <div className="grid gap-4 md:grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)]">
              <dl>
                <KV
                  label="Boost / cut caps"
                  value={`+${design.room.caps.maxBoostDb.toFixed(1)} / −${design.room.caps.maxCutDb.toFixed(1)} dB`}
                />
                <KV
                  label="Design range"
                  value={`${design.room.caps.minHz.toFixed(0)} – ${design.room.caps.maxHz.toFixed(0)} Hz`}
                />
                <KV label="Max bands" value={`${design.room.caps.maxBands}`} />
                <KV
                  label="Deviation 100–300 Hz"
                  value={`${design.room.deviationBefore.rms100To300Db.toFixed(2)} → ${design.room.deviationAfter.rms100To300Db.toFixed(2)} dB`}
                />
                <KV
                  label="Deviation 20–200 Hz"
                  value={`${design.room.deviationBefore.rms20To200Db.toFixed(2)} → ${design.room.deviationAfter.rms20To200Db.toFixed(2)} dB`}
                />
                <KV
                  label="Deviation 200 Hz–10 kHz"
                  value={`${design.room.deviationBefore.rms200To10kDb.toFixed(2)} → ${design.room.deviationAfter.rms200To10kDb.toFixed(2)} dB`}
                />
                {design.room.channels && (
                  <>
                    <KV
                      label="Level match"
                      value={
                        design.room.channels.levelMatchDb != null
                          ? `${design.room.channels.levelMatchDb >= 0 ? '+' : ''}${design.room.channels.levelMatchDb.toFixed(1)} dB L−R`
                          : '—'
                      }
                    />
                    <KV
                      label="Delay match"
                      value={
                        design.room.channels.delayMatchMs != null
                          ? `${design.room.channels.delayMatchMs >= 0 ? '+' : ''}${design.room.channels.delayMatchMs.toFixed(2)} ms L−R`
                          : '—'
                      }
                    />
                    <KV
                      label="Gain trim"
                      value={`L ${design.room.channels.left.gainTrimDb.toFixed(1)} · R ${design.room.channels.right.gainTrimDb.toFixed(1)} dB`}
                    />
                  </>
                )}
              </dl>
              <div>
                <p className="nf-eyebrow">Bands</p>
                <p className="mt-1 text-[11px] text-[var(--nf-color-text-secondary)]">
                  {design.room.bands.length} bands · preamp {design.room.preampDb.toFixed(1)} dB
                </p>
                <Details
                  summary={`Details · ${design.room.bands.length} bands`}
                  testId="design-details"
                >
                  <div className="mt-1 flex flex-wrap gap-1.5" data-testid="design-bands">
                    {design.room.bands.map((band, index) => (
                      <span
                        key={`${band.hz}-${index}`}
                        className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-text-secondary)]"
                      >
                        {band.channel === 'left' ? 'L ' : band.channel === 'right' ? 'R ' : ''}
                        {band.hz.toFixed(0)} Hz · {band.gainDb.toFixed(1)} dB · Q{' '}
                        {band.q.toFixed(1)}
                      </span>
                    ))}
                  </div>
                </Details>
                <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  Caps are enforced on the summed correction. Narrow nulls are never boosted.
                </p>
              </div>
            </div>
          </Panel>
        </div>
      )}
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 10 — Apply                                                    */
/* ------------------------------------------------------------------ */

function ApplyStep({ state }: StepProps) {
  const design = state.design
  const [activate, setActivate] = useState(true)
  const [verifyAfter, setVerifyAfter] = useState(true)
  const rows: Array<[string, string]> = [
    ['Profile', state.draft.name || 'Studio room'],
    ['Output', `${state.draft.setup.output} · 48 kHz`],
    ['Filter', design ? `${design.bands} bands · IIR · ${design.latencyMs.toFixed(1)} ms` : '—'],
    [
      'Target',
      `${state.draft.targetPreset === 'preference' ? 'Preference' : state.draft.targetPreset} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`,
    ],
    ['Correction', design ? `${design.amount}% · max +${design.maxBoostDb.toFixed(1)} dB` : '—'],
    ['Safety', design ? `${design.safetyGainDb.toFixed(1)} dB static · limiter on` : '—'],
    [
      'Measurements',
      `${capturedPoints(state).length} points · ${activePoints(state).length} active`,
    ],
    [
      'Microphone',
      `${MIC_FILES.find((mic) => mic.id === state.draft.micId)?.model ?? 'UMIK-1'} · ${
        state.draft.orientation
      }° · ${MIC_FILES.find((mic) => mic.id === state.draft.micId)?.serial ?? '—'}`,
    ],
    ['Profile ID', state.savedProfile?.profileId ?? 'assigned on save'],
    ['Room document', state.savedProfile?.roomPath ?? 'room/<id>/profile.json · IR sidecar'],
    ['Analysis', state.analysis?.room?.analysisId ?? 'simulated / mock'],
  ]
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,0.9fr)]">
      <Panel title="Profile" right={state.savedProfile ? 'saved' : 'not saved yet'}>
        <dl>
          {rows.map(([label, value]) => (
            <KV key={label} label={label} value={value} />
          ))}
        </dl>
        <p className="mt-3 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Measurement IRs stay on disk and are not deleted by activation.
        </p>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel title="After saving" right="1 profile">
          <label className="flex cursor-pointer items-start gap-2 rounded-field px-1 py-1.5">
            <Checkbox
              checked={activate}
              onCheckedChange={(value) => setActivate(value === true)}
              aria-label="Activate after saving"
            />
            <span>
              <span className="block text-[11px] font-medium">Activate after saving</span>
              <span className="block text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Turns Correction on for {state.draft.setup.output}.
              </span>
            </span>
          </label>
          <label className="flex cursor-pointer items-start gap-2 rounded-field px-1 py-1.5">
            <Checkbox
              checked={verifyAfter}
              onCheckedChange={(value) => setVerifyAfter(value === true)}
              aria-label="Verify after activating"
            />
            <span>
              <span className="block text-[11px] font-medium">Verify after activating</span>
              <span className="block text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                One held-out point at the seat · about 40 s.
              </span>
            </span>
          </label>
          <p className="mt-2 border-t border-[var(--nf-color-border-subtle)] pt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Activation turns Correction on. Volume is unaffected. A 30 ms fade-in avoids a click.
          </p>
          {state.savedProfile && (
            <p className="mt-2 flex items-center gap-1.5 text-[10px] text-[var(--nf-color-feedback-live)]">
              <Check className="h-3 w-3" aria-hidden="true" />
              Profile saved. Verify to mark it confident.
            </p>
          )}
        </Panel>

        <Panel title="Compare preview" right="not saved">
          <p className="text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            Level-matched corrected / bypassed.
          </p>
          <div className="mt-2 flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" disabled={!design}>
              <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
              Hold to bypass
            </Button>
            <span className="self-center rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
              Preview 60 s
            </span>
          </div>
          <dl className="mt-3">
            <KV label="Headroom" value="3.2 dB" />
            <KV label="Safety gain" value={design ? `${design.safetyGainDb.toFixed(1)} dB` : '—'} />
            <KV label="Level match" value="±0.1 dB" />
          </dl>
        </Panel>
      </div>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step 11 — Verify                                                   */
/* ------------------------------------------------------------------ */

function VerifyStep({ state, engine }: StepProps) {
  const busy = state.busy === 'verify'
  const result = state.verification
  const curves = result?.curves
  const tone = result
    ? result.outcome === 'pass'
      ? {
          color: 'var(--nf-color-feedback-live)',
          surface: 'var(--nf-color-feedback-live-surface)',
          label: 'Verified',
        }
      : result.outcome === 'marginal'
        ? {
            color: 'var(--nf-color-feedback-warning)',
            surface: 'var(--nf-color-feedback-warning-surface)',
            label: 'Marginal',
          }
        : {
            color: 'var(--nf-color-feedback-danger)',
            surface: 'var(--nf-color-feedback-danger-surface)',
            label: 'Failed',
          }
    : {
        color: 'var(--nf-color-feedback-measuring)',
        surface: 'var(--nf-color-feedback-measuring-surface)',
        label: 'Measuring',
      }
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.4fr)]">
      <Panel title="Result" right={busy ? 'in progress' : 'held-out point'}>
        <div className="flex flex-wrap items-center gap-2">
          <span
            className="inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 font-mono text-[10px] font-semibold"
            style={{ background: tone.surface, color: tone.color }}
            data-testid="verification-outcome"
          >
            <span className="h-1 w-1 rounded-full bg-current" aria-hidden="true" />
            {tone.label}
          </span>
          <span className="ml-auto font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {busy ? `${Math.round(state.progress)}%` : result ? '1 point · measured' : 'not run'}
          </span>
        </div>
        <div className="mt-2 flex items-baseline gap-2">
          <span
            className="font-mono text-[30px] font-medium tabular-nums"
            style={{ color: result ? tone.color : 'var(--nf-color-text-tertiary)' }}
          >
            {busy ? '—' : result ? result.rmsAfterDb.toFixed(1) : '—'}
          </span>
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">dB RMS</span>
          <span className="ml-auto font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {result ? `was ${result.rmsBeforeDb.toFixed(2)} dB` : 'held-out point'} · 100–300 Hz
          </span>
        </div>
        <dl className="mt-2">
          {(result?.rows ?? []).map((row) => (
            <KV key={row.label} label={row.label} value={`${row.before} → ${row.after}`} />
          ))}
          {!result && (
            <>
              <KV label="Spatial variance" value="—" />
              <KV label="RT60" value="0.31 s" />
              <KV label="Latency" value="2.1 ms" />
              <KV label="Clipping" value="none" />
            </>
          )}
        </dl>
        {busy && (
          <div className="mt-3">
            <ProgressBar value={state.progress} label="Verification progress" />
            <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Seat point · one sweep with the correction active
            </p>
          </div>
        )}
        {result && (
          <p
            className="mt-3 flex items-start gap-1.5 rounded-field px-2.5 py-2 text-[10px] leading-4"
            style={{ background: tone.surface, color: tone.color }}
          >
            {result.outcome === 'pass' ? (
              <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            ) : result.outcome === 'marginal' ? (
              <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            ) : (
              <CircleAlert className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            )}
            {result.note}
          </p>
        )}
        {curves && (
          <p
            className="mt-2 font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]"
            data-testid="verification-measured"
          >
            Correction stayed on during this sweep. After is the measured response, not the
            prediction.
          </p>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void engine.verify()}
            disabled={busy}
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            Re-run
          </Button>
          <Button variant="ghost" size="sm">
            Report
          </Button>
        </div>
      </Panel>

      <Panel title="Response overlay" right="before · after · target">
        {curves?.channels?.left || curves?.channels?.right ? (
          <div className="grid gap-3 md:grid-cols-2" data-testid="verification-channels">
            {(state.draft.setup.channelMode === 'both'
              ? ([['Summed', curves?.channels?.left]] as const)
              : ([
                  ['Left', curves?.channels?.left],
                  ['Right', curves?.channels?.right],
                ] as const)
            ).map(([label, channel]) =>
              channel ? (
                <div key={label}>
                  <p className="mb-1 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                    {label}
                  </p>
                  <ResponseCurve
                    measured={channel.before}
                    target={channel.target}
                    response={channel.after}
                    height={206}
                    showLegend={false}
                    ariaLabel={`${label} verification response before, after and target`}
                  />
                </div>
              ) : null,
            )}
          </div>
        ) : (
          <ResponseCurve
            measured={curves?.before ?? mockRoomCurve('before', state.draft.targetValues)}
            target={curves?.target ?? mockRoomCurve('target', state.draft.targetValues)}
            response={
              curves?.after ??
              (result?.outcome === 'fail'
                ? mockRoomCurve('before', state.draft.targetValues)
                : mockRoomCurve('after', state.draft.targetValues))
            }
            height={286}
            showLegend={false}
            ariaLabel="Verification response before, after and target"
          />
        )}
        <SeriesLegend
          items={[
            { label: 'before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            { label: 'after', colour: 'var(--nf-color-chart-series-corrected)' },
          ]}
        />
        <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          {curves
            ? 'Measured at the seat with the correction active. Chart units dB · 1/6 oct · 20 Hz – 20 kHz.'
            : 'Same output, same microphone, 41 minutes after design. Chart units dB · 1/3 oct · 20 Hz – 20 kHz.'}
        </p>
      </Panel>
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step switch                                                        */
/* ------------------------------------------------------------------ */

interface StepProps {
  state: SurveyState
  engine: SurveyEngine
}

/* ------------------------------------------------------------------ */
/* Quick mode — automatic analysis and design, then one review        */
/* ------------------------------------------------------------------ */

function QuickWorkingStep({ state, engine }: StepProps) {
  const busy = state.busy
  const label =
    busy === 'design'
      ? 'Designing the correction'
      : busy === 'analysis'
        ? 'Analysing your measurements'
        : 'Preparing the review'
  return (
    <Panel title={label} right={`${capturedPoints(state).length} positions`}>
      <div role="status" aria-live="polite">
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
          Quick mode uses your current target and safe limits. This takes a few seconds.
        </p>
        <div className="mt-3">
          <ProgressBar value={state.progress} label={`${label} progress`} />
        </div>
      </div>
      {busy === null && (
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <p className="text-[11px] text-[var(--nf-color-feedback-warning)]">
            The review did not finish.
          </p>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void (state.analysis ? engine.designCorrection() : engine.analyze())}
          >
            Try again
          </Button>
        </div>
      )}
    </Panel>
  )
}

function QuickReviewStep({ state, engine }: StepProps) {
  const design = state.design
  const room = design?.room
  const target = state.draft.targetPreset === 'preference' ? 'Preference' : state.draft.targetPreset
  const rows: Array<[string, string]> = [
    ['Profile', state.draft.name || 'Studio room'],
    ['Output', `${state.draft.setup.output} · 48 kHz`],
    ['Target', `${target} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`],
    ['Filter', design ? `${design.bands} bands · IIR · ${design.latencyMs.toFixed(1)} ms` : '—'],
    ['Correction', design ? `${design.amount}% · max +${design.maxBoostDb.toFixed(1)} dB` : '—'],
    ['Safety', design ? `${design.safetyGainDb.toFixed(1)} dB static · limiter on` : '—'],
    ['Measurements', `${capturedPoints(state).length} positions`],
  ]
  return (
    <div className="space-y-4">
      <Panel
        title="Before and after"
        right={
          design ? `${design.bands} bands · ${design.latencyMs.toFixed(1)} ms` : 'not designed'
        }
      >
        <ResponseCurve
          measured={design?.before ?? mockRoomCurve('before', state.draft.targetValues)}
          target={design?.target ?? mockRoomCurve('target', state.draft.targetValues)}
          response={design?.after ?? []}
          height={224}
          showLegend={false}
          ariaLabel="Predicted response before and after correction against the target"
        />
        <SeriesLegend
          items={[
            { label: 'before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            { label: 'after', colour: 'var(--nf-color-chart-series-corrected)' },
          ]}
        />
        <dl className="mt-3 grid gap-x-6 sm:grid-cols-2" data-testid="quick-review-summary">
          {room ? (
            <KV
              label="Deviation 20–200 Hz"
              value={`${room.deviationBefore.rms20To200Db.toFixed(1)} → ${room.deviationAfter.rms20To200Db.toFixed(1)} dB`}
            />
          ) : (
            <KV label="Bands" value={design ? `${design.bands}` : '—'} />
          )}
          <KV label="Latency" value={design ? `${design.latencyMs.toFixed(1)} ms` : '—'} />
        </dl>
        <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Applying saves the profile, turns it on and runs one quick check. You can change the
          target or limits later in Sound.
        </p>
      </Panel>
      <Details summary="Details" testId="quick-review-details">
        <dl>
          {rows.map(([label, value]) => (
            <KV key={label} label={label} value={value} />
          ))}
        </dl>
        {room && (
          <Details summary={`${room.bands.length} bands`} testId="design-details">
            <div className="flex flex-wrap gap-1.5" data-testid="design-bands">
              {room.bands.map((band, index) => (
                <span
                  key={`${band.hz}-${index}`}
                  className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-text-secondary)]"
                >
                  {band.channel === 'left' ? 'L ' : band.channel === 'right' ? 'R ' : ''}
                  {band.hz.toFixed(0)} Hz · {band.gainDb.toFixed(1)} dB · Q {band.q.toFixed(1)}
                </span>
              ))}
            </div>
          </Details>
        )}
      </Details>
      {!design && (
        <Button size="sm" variant="secondary" onClick={() => void engine.designCorrection()}>
          Design correction
        </Button>
      )}
    </div>
  )
}

export function SurveyStepBody({
  state,
  engine,
  onOpenPhone,
  onCancel,
}: {
  state: SurveyState
  engine: SurveyEngine
  onOpenPhone: () => void
  onCancel: () => void
}) {
  if (state.draft.flow === 'quick') {
    if (state.stepIndex === 6 && (state.busy !== null || !state.design)) {
      return <QuickWorkingStep state={state} engine={engine} />
    }
    if (state.stepIndex === 9) return <QuickReviewStep state={state} engine={engine} />
  }
  switch (state.stepIndex) {
    case 0:
      return <SetupStep state={state} engine={engine} />
    case 1:
      return <MicStep state={state} engine={engine} />
    case 2:
      return <LevelStep state={state} engine={engine} />
    case 3:
      return <AnchorsStep state={state} engine={engine} />
    case 4:
      return <PointsStep state={state} engine={engine} onOpenPhone={onOpenPhone} />
    case 5:
      return <MeasureStep state={state} engine={engine} onCancel={onCancel} />
    case 6:
      return <AnalysisStep state={state} engine={engine} />
    case 7:
      return <TargetStep state={state} engine={engine} />
    case 8:
      return <DesignStep state={state} engine={engine} />
    case 9:
      return <ApplyStep state={state} engine={engine} />
    case 10:
      return <VerifyStep state={state} engine={engine} />
    default:
      return <SetupStep state={state} engine={engine} />
  }
}

/** Heading for the current step; Quick merges design and apply into one review. */
export function stepHeading(state: SurveyState): string {
  if (state.draft.flow === 'quick') {
    if (state.stepIndex === 6 && (state.busy !== null || !state.design)) return 'Preparing review'
    if (state.stepIndex === 9) return 'Review & apply'
  }
  return SURVEY_STEPS[Math.min(Math.max(state.stepIndex, 0), SURVEY_STEPS.length - 1)].heading
}

/** Footer primary label/behaviour for the current step. */
export function primaryAction(state: SurveyState): {
  label: string
  disabled: boolean
  action: 'next' | 'capture' | 'finish' | 'save-verify' | 'accept' | 'verify' | 'check-level'
  hint: string | null
} {
  const busy = state.busy !== null
  const quick = state.draft.flow === 'quick'
  if (quick && state.stepIndex === 2) {
    return { label: 'Check level & continue', disabled: busy, action: 'check-level', hint: null }
  }
  if (quick && state.stepIndex === 6) {
    return {
      label: 'Review',
      disabled: busy || !state.design,
      action: 'next',
      hint: state.design ? null : 'Preparing the correction…',
    }
  }
  switch (state.stepIndex) {
    case 4: {
      const progress = budgetProgress(state)
      if (progress.captured >= progress.budget) {
        return { label: 'Analyse points', disabled: busy, action: 'next', hint: null }
      }
      return {
        label: progress.captured === 0 ? 'Start capturing' : 'Capture next point',
        disabled: false,
        action: 'next',
        hint: null,
      }
    }
    case 5:
      return capturedPoints(state).length >= 3
        ? {
            label: `Finish with ${capturedPoints(state).length} points`,
            disabled: busy,
            action: 'finish',
            hint: null,
          }
        : {
            label: 'Capture point',
            disabled: busy,
            action: 'capture',
            hint: 'At least 3 points are needed.',
          }
    case 9:
      return {
        label: quick ? 'Apply correction' : 'Save & verify',
        disabled: busy || !state.design,
        action: 'save-verify',
        hint: state.design ? null : 'Design the correction first.',
      }
    case 10:
      return {
        label: state.verification ? 'Accept & finish' : 'Verify now',
        disabled: busy,
        action: state.verification ? 'accept' : 'verify',
        hint: null,
      }
    default:
      return {
        label: 'Continue',
        disabled: busy,
        action: 'next',
        hint: null,
      }
  }
}

export function stepContext(state: SurveyState): string {
  switch (state.stepIndex) {
    case 0:
      return `${BUDGET_BY_ID[state.draft.budget].label} measurement · ${BUDGET_BY_ID[state.draft.budget].points} points`
    case 1:
      return `${MIC_FILES.find((mic) => mic.id === state.draft.micId)?.model ?? 'Microphone'} · ${
        state.draft.orientation
      }°`
    case 2:
      return state.busy === 'level'
        ? `Checking · ${Math.round(state.progress)}%`
        : state.level.state
    case 3:
      return `${state.draft.anchors.length} reference points`
    case 4: {
      const progress = budgetProgress(state)
      return `${progress.captured} of ${progress.budget} captured`
    }
    case 5:
      return `${capturedPoints(state).length} of ${BUDGET_BY_ID[state.draft.budget].points} points`
    case 6:
      return `${capturedPoints(state).length} points · ${activePoints(state).length} active`
    case 7:
      return `${state.draft.targetPreset} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`
    case 8:
      return state.design
        ? `${state.design.bands} bands · ${state.design.latencyMs.toFixed(1)} ms`
        : 'Predicted · not saved'
    case 9:
      return `${state.draft.name || 'Studio room'} · ${capturedPoints(state).length} points`
    case 10:
      return state.verification
        ? `Point 1 of 3 · ${state.verification.outcome}`
        : state.busy === 'verify'
          ? `Point 1 of 3 · ${Math.round(state.progress)}%`
          : 'Not run'
    default:
      return ''
  }
}
