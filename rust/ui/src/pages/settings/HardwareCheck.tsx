import { useEffect, useState, type ReactNode } from 'react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { isTauri } from '@/lib/api'
import * as diag from '@/lib/diagnosticsApi'
import { saveReportBundle } from '@/lib/reportBundle'
import { DropoutsCard } from '@/pages/settings/DropoutsCard'
import type {
  AppExclusionCheck,
  CheckInput,
  CheckStatus,
  CorrectionCheck,
  DeviceRow,
  DevicesCheck,
  ExportResult,
  LoopbackCheck,
  PhoneLinkCheck,
  SurveyCheck,
  SweepRoute,
} from '@/lib/diagnosticsApi'

type CheckId = 'devices' | 'sweep' | 'loopback' | 'correction' | 'exclusion' | 'survey' | 'phone'

interface Result {
  status: CheckStatus
  summary: string
  details: unknown
  answer?: string
}

type Results = Partial<Record<CheckId, Result>>

const ORDER: ReadonlyArray<{ id: CheckId; title: string; hint: string }> = [
  {
    id: 'devices',
    title: 'Devices',
    hint: 'Lists inputs and outputs and does a one-step volume write that is restored.',
  },
  {
    id: 'sweep',
    title: 'Sweep playback',
    hint: 'Plays a quiet sweep to the left, right and both channels. Tell us what you heard.',
  },
  {
    id: 'loopback',
    title: 'Loopback measurement',
    hint: 'Plays a quiet sweep and records it through the chosen input to check timing and level.',
  },
  {
    id: 'correction',
    title: 'Correction stage',
    hint: 'Enables a test correction, toggles bypass and checks the crossfade and alignment delay. No audio plays.',
  },
  {
    id: 'exclusion',
    title: 'App exclusions',
    hint: 'Shows whether the live tap is excluding a chosen app. Needs system audio running.',
  },
  {
    id: 'survey',
    title: 'Measurement persistence',
    hint: 'Saves a throwaway synthetic recording, reloads it, verifies its SHA-256 and deletes it.',
  },
  {
    id: 'phone',
    title: 'Phone link',
    hint: 'Remote listener, pinned certificate and whether a paired phone is connected right now. Never shows secrets.',
  },
]

const STATUS_LABEL: Record<CheckStatus, string> = {
  pass: 'Pass',
  fail: 'Fail',
  skipped: 'Skipped',
  notRun: 'Not run',
}

/** Status pill tone (styles.css .nf-badge). */
const STATUS_TONE: Record<CheckStatus, string> = {
  pass: 'live',
  fail: 'warning',
  skipped: 'neutral',
  notRun: 'neutral',
}

/** Checks that play or record through Core Audio, so they only run on macOS. */
const AUDIO_CHECK_IDS: readonly CheckId[] = ['sweep', 'loopback']

const CHANNEL_CHOICES: ReadonlyArray<{ route: SweepRoute; label: string; channels: number[] }> = [
  { route: 'left', label: 'Left', channels: [0] },
  { route: 'right', label: 'Right', channels: [1] },
  { route: 'both', label: 'Both', channels: [0, 1] },
]

function errorText(error: unknown): string {
  if (error && typeof error === 'object' && 'message' in error) {
    return String((error as { message: unknown }).message)
  }
  return String(error)
}

function StatusBadge({ status, unavailable }: { status: CheckStatus; unavailable?: boolean }) {
  // A check that needs another platform says so instead of "Not run".
  const label = unavailable ? 'Not available' : STATUS_LABEL[status]
  return (
    <span
      data-testid="check-status"
      data-status={unavailable ? 'unavailable' : status}
      data-tone={unavailable ? 'neutral' : STATUS_TONE[status]}
      className="nf-badge !text-[11px]"
    >
      <span className="nf-badge-dot" aria-hidden="true" />
      {label}
    </span>
  )
}

function CheckCard({
  id,
  title,
  hint,
  result,
  children,
  action,
  unavailable = false,
}: {
  id: CheckId
  title: string
  hint: string
  result: Result | undefined
  children?: ReactNode
  action?: ReactNode
  /** The check needs macOS and this system is not macOS. */
  unavailable?: boolean
}) {
  const status = result?.status ?? 'notRun'
  return (
    <section
      className="nf-card p-5"
      aria-labelledby={`check-${id}-title`}
      data-testid={`check-${id}`}
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-1">
          <h3 id={`check-${id}-title`} className="text-[14px] font-semibold">
            {title}
          </h3>
          <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            {hint}
          </p>
        </div>
        <div className="flex items-center gap-3">
          <StatusBadge status={status} unavailable={unavailable && !result} />
          {action}
        </div>
      </div>
      {children}
      {result && (
        <>
          <p className="mt-3 text-[12px] leading-5" data-testid={`check-${id}-summary`}>
            {result.summary}
          </p>
          {result.answer && (
            <p className="mt-1 text-[11px] text-[var(--nf-color-text-secondary)]">
              You said: {result.answer}
            </p>
          )}
          <details className="mt-2">
            <summary className="cursor-pointer text-[11px] text-[var(--nf-color-text-secondary)]">
              Raw details
            </summary>
            <pre className="nf-well mt-2 max-h-64 overflow-auto p-3 font-mono text-[11px] leading-4">
              {JSON.stringify(result.details, null, 2)}
            </pre>
          </details>
        </>
      )}
    </section>
  )
}

function LevelSlider({
  value,
  onChange,
  disabled,
}: {
  value: number
  onChange: (next: number) => void
  disabled?: boolean
}) {
  return (
    <label className="flex items-center gap-2 text-[11px] text-[var(--nf-color-text-secondary)]">
      <span className="whitespace-nowrap">Check level {value} dBFS</span>
      <input
        type="range"
        aria-label="Check level"
        min={diag.CHECK_LEVEL_MIN_DBFS}
        max={diag.CHECK_LEVEL_MAX_DBFS}
        step={1}
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(Number(event.target.value))}
        className="nf-range w-40"
        style={{
          ['--range-progress' as string]: `${((value - diag.CHECK_LEVEL_MIN_DBFS) / (diag.CHECK_LEVEL_MAX_DBFS - diag.CHECK_LEVEL_MIN_DBFS)) * 100}%`,
        }}
      />
      <span className="whitespace-nowrap font-mono text-[11px]">
        max {diag.CHECK_LEVEL_MAX_DBFS} dBFS
      </span>
    </label>
  )
}

function SelectField({
  label,
  value,
  options,
  onChange,
}: {
  label: string
  value: string
  options: Array<{ value: string; label: string }>
  onChange: (value: string) => void
}) {
  return (
    <label className="flex flex-col gap-1 text-[11px] text-[var(--nf-color-text-secondary)]">
      {label}
      <select
        aria-label={label}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className="nf-select h-8"
      >
        {options.length === 0 && <option value="">None found</option>}
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    </label>
  )
}

export function HardwareCheck() {
  const host = useHostPermissions()
  const audioChecksAvailable = host?.platform === 'macos'
  // Known only once the platform has loaded; until then nothing is marked unavailable.
  const audioUnavailable = host !== null && !audioChecksAvailable
  const [results, setResults] = useState<Results>({})
  const [busy, setBusy] = useState<CheckId | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [devices, setDevices] = useState<DeviceRow[]>([])
  const [writeTest, setWriteTest] = useState(true)
  const [level, setLevel] = useState<number>(diag.CHECK_LEVEL_DEFAULT_DBFS)
  const [sweepOutput, setSweepOutput] = useState('')
  const [sweepHeard, setSweepHeard] = useState<Partial<Record<SweepRoute, boolean>>>({})
  const [sweepPlaying, setSweepPlaying] = useState<SweepRoute | null>(null)
  const [loopbackInput, setLoopbackInput] = useState('')
  const [loopbackOutput, setLoopbackOutput] = useState('')
  const [appCandidates, setAppCandidates] = useState<diag.AppCandidate[]>([])
  const [appChoice, setAppChoice] = useState('')
  const [reportPath, setReportPath] = useState('')
  const [exported, setExported] = useState<ExportResult | null>(null)

  useEffect(() => {
    void diag
      .diagnosticsReportPath()
      .then((suggestion) => setReportPath(suggestion.path))
      .catch(() => setReportPath(''))
  }, [])

  const setResult = (id: CheckId, result: Result) =>
    setResults((current) => ({ ...current, [id]: result }))

  const outputs = devices.filter((device) => device.kind === 'output')
  const inputs = devices.filter((device) => device.kind === 'input')
  const sweepOutputUid = outputs.some((device) => device.uid === sweepOutput)
    ? sweepOutput
    : (outputs[0]?.uid ?? '')
  const loopbackInputUid = inputs.some((device) => device.uid === loopbackInput)
    ? loopbackInput
    : (inputs[0]?.uid ?? '')
  const loopbackOutputUid = outputs.some((device) => device.uid === loopbackOutput)
    ? loopbackOutput
    : (outputs[0]?.uid ?? '')

  const runDevices = async () => {
    setBusy('devices')
    setError(null)
    try {
      const check: DevicesCheck = await diag.diagnosticsDevices(writeTest)
      setDevices(check.devices)
      setResult('devices', { status: check.status, summary: check.summary, details: check })
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      setBusy(null)
    }
  }

  const playSweep = async (route: SweepRoute) => {
    const choice = CHANNEL_CHOICES.find((item) => item.route === route)
    if (!choice || !sweepOutputUid) return
    setSweepPlaying(route)
    setError(null)
    try {
      const outcome = await diag.diagnosticsPlaySweep({
        outputUid: sweepOutputUid,
        channels: choice.channels,
        levelDbfs: level,
      })
      if (outcome.stopped) setError('Sweep stopped.')
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      setSweepPlaying(null)
    }
  }

  const answerSweep = (route: SweepRoute, heard: boolean) => {
    const next = { ...sweepHeard, [route]: heard }
    setSweepHeard(next)
    const answered = CHANNEL_CHOICES.map((item) => next[item.route])
    const status: CheckStatus = answered.includes(false)
      ? 'fail'
      : answered.every((value) => value === true)
        ? 'pass'
        : 'skipped'
    const said = CHANNEL_CHOICES.map(
      (item) =>
        `${item.label}: ${next[item.route] === undefined ? 'not asked' : next[item.route] ? 'heard' : 'did not hear'}`,
    ).join(', ')
    setResult('sweep', {
      status,
      summary:
        status === 'pass'
          ? 'Heard the sweep on left, right and both.'
          : status === 'fail'
            ? 'At least one channel was not heard. Check cabling, output routing and the device channel map.'
            : 'Play each channel and confirm what you heard.',
      details: { route: next, level },
      answer: said,
    })
  }

  const runLoopback = async () => {
    if (!loopbackInputUid || !loopbackOutputUid) return
    setBusy('loopback')
    setError(null)
    try {
      const check: LoopbackCheck = await diag.diagnosticsLoopback({
        inputUid: loopbackInputUid,
        inputChannel: 0,
        outputUid: loopbackOutputUid,
        leftChannel: 0,
        rightChannel: 1,
        loopbackChannel: null,
        levelDbfs: level,
      })
      setResult('loopback', {
        status: check.status,
        summary: check.stopped
          ? 'Stopped before the check finished.'
          : [check.summary, ...check.warnings].join(' '),
        details: check,
      })
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      setBusy(null)
    }
  }

  const runSimple = async <T,>(
    id: CheckId,
    call: () => Promise<T>,
    toResult: (value: T) => Result,
  ) => {
    setBusy(id)
    setError(null)
    try {
      setResult(id, toResult(await call()))
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      setBusy(null)
    }
  }

  const runExclusion = async (identifier: string | null) => {
    setBusy('exclusion')
    setError(null)
    try {
      const check: AppExclusionCheck = await diag.diagnosticsAppExclusion(identifier)
      setAppCandidates(check.candidates)
      if (!appChoice && check.candidates[0]) setAppChoice(check.candidates[0].identifier)
      if (identifier) {
        setResult('exclusion', { status: check.status, summary: check.summary, details: check })
      }
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      setBusy(null)
    }
  }

  const stop = async () => {
    try {
      await diag.diagnosticsStopAudio()
    } catch (caught) {
      setError(errorText(caught))
    }
  }

  /** What the report says about each check. Checks that need macOS are skipped here. */
  const reportChecks = (): CheckInput[] =>
    ORDER.map(({ id, title }) => {
      const result = results[id]
      if (audioUnavailable && AUDIO_CHECK_IDS.includes(id)) {
        return {
          id,
          title,
          status: 'skipped',
          summary: 'Not available on this system. It needs macOS Core Audio.',
        }
      }
      return {
        id,
        title,
        status: result?.status ?? 'notRun',
        summary: result?.summary ?? 'Not run yet.',
        answer: result?.answer,
        details: result?.details ?? null,
      }
    })

  const exportReport = async () => {
    setError(null)
    try {
      // Cancelling the Save panel writes nothing.
      const result = await saveReportBundle(reportChecks(), reportPath)
      if (result) setExported(result)
    } catch (caught) {
      setError(errorText(caught))
    }
  }

  const reportOnGitHub = async () => {
    setError(null)
    try {
      await diag.diagnosticsOpenBugReport(reportChecks())
    } catch (caught) {
      setError(errorText(caught))
    }
  }

  const audioBusy = sweepPlaying !== null || busy === 'loopback'

  return (
    <div className="flex flex-col gap-4" data-testid="hardware-check">
      <div>
        <p className="nf-eyebrow">Diagnostics</p>
        <h2 className="mt-1 text-[17px] font-semibold">Hardware check</h2>
        <p className="mt-1 text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
          Checks the things automated tests cannot reach: your devices, your speakers, your
          microphone and your phone. Audio plays only when you press a Run or Play button, starts
          quiet and never goes near full scale.
        </p>
      </div>

      <DropoutsCard />

      {error && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-warning)]">
          {error}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2 text-[11px] text-[var(--nf-color-text-secondary)]">
          <input
            type="checkbox"
            aria-label="Include volume write test"
            checked={writeTest}
            onChange={(event) => setWriteTest(event.target.checked)}
            className="h-3.5 w-3.5 accent-[var(--accent)]"
          />
          Include a one-point volume write (restored)
        </label>
        <LevelSlider value={level} onChange={setLevel} disabled={audioBusy} />
        {audioBusy && (
          <Button variant="destructive" size="sm" onClick={() => void stop()}>
            Stop
          </Button>
        )}
      </div>

      <CheckCard
        id="devices"
        title={ORDER[0].title}
        hint={ORDER[0].hint}
        result={results.devices}
        action={
          <Button size="sm" onClick={() => void runDevices()} disabled={busy !== null}>
            Run
          </Button>
        }
      >
        {devices.length > 0 && (
          <ul className="mt-3 grid gap-1 text-[11px]" aria-label="Devices found">
            {devices.map((device) => (
              <li key={device.uid} className="flex flex-wrap gap-x-3">
                <span className="font-medium">{device.name}</span>
                <span className="text-[var(--nf-color-text-secondary)]">
                  {device.kind} · {device.transport} ·{' '}
                  {device.kind === 'output' ? device.outputChannels : device.inputChannels} ch ·{' '}
                  {(device.nominalSampleRate / 1000).toFixed(1)} kHz
                  {device.volume ? ` · volume ${device.volume.levelPercent}%` : ''}
                </span>
              </li>
            ))}
          </ul>
        )}
      </CheckCard>

      <CheckCard
        id="sweep"
        title={ORDER[1].title}
        hint={ORDER[1].hint}
        result={results.sweep}
        unavailable={audioUnavailable}
      >
        {audioUnavailable && (
          <PlatformNote className="mt-3" tone="warning" title="Not available on this system">
            The hardware check plays audio through Core Audio, so sweep playback and loopback run on
            macOS.
          </PlatformNote>
        )}
        <div className="mt-3 flex flex-wrap items-end gap-3">
          <SelectField
            label="Output device"
            value={sweepOutputUid}
            options={outputs.map((device) => ({ value: device.uid, label: device.name }))}
            onChange={setSweepOutput}
          />
          {CHANNEL_CHOICES.map((choice) => (
            <div key={choice.route} className="flex flex-col gap-1">
              <Button
                variant="secondary"
                size="sm"
                disabled={!audioChecksAvailable || !sweepOutputUid || audioBusy}
                onClick={() => void playSweep(choice.route)}
              >
                Play {choice.label.toLowerCase()}
              </Button>
              {sweepHeard[choice.route] === undefined ? null : (
                <span className="text-[11px] text-[var(--nf-color-text-secondary)]">
                  {sweepHeard[choice.route] ? 'Heard' : 'Not heard'}
                </span>
              )}
              {sweepPlaying === null && (
                <div className="flex gap-1">
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={!audioChecksAvailable}
                    aria-label={`I heard it on ${choice.label.toLowerCase()}`}
                    onClick={() => answerSweep(choice.route, true)}
                  >
                    I heard it
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={!audioChecksAvailable}
                    aria-label={`Didn't hear it on ${choice.label.toLowerCase()}`}
                    onClick={() => answerSweep(choice.route, false)}
                  >
                    Didn&apos;t hear it
                  </Button>
                </div>
              )}
            </div>
          ))}
        </div>
      </CheckCard>

      <CheckCard
        id="loopback"
        title={ORDER[2].title}
        hint={ORDER[2].hint}
        result={results.loopback}
        unavailable={audioUnavailable}
        action={
          <Button
            size="sm"
            onClick={() => void runLoopback()}
            disabled={
              !audioChecksAvailable || busy !== null || !loopbackInputUid || !loopbackOutputUid
            }
          >
            Run
          </Button>
        }
      >
        {audioUnavailable && (
          <PlatformNote className="mt-3" tone="warning" title="Not available on this system">
            The hardware check plays audio through Core Audio, so sweep playback and loopback run on
            macOS.
          </PlatformNote>
        )}
        <div className="mt-3 flex flex-wrap items-end gap-3">
          <SelectField
            label="Measurement input"
            value={loopbackInputUid}
            options={inputs.map((device) => ({ value: device.uid, label: device.name }))}
            onChange={setLoopbackInput}
          />
          <SelectField
            label="Loopback output"
            value={loopbackOutputUid}
            options={outputs.map((device) => ({ value: device.uid, label: device.name }))}
            onChange={setLoopbackOutput}
          />
        </div>
      </CheckCard>

      <CheckCard
        id="correction"
        title={ORDER[3].title}
        hint={ORDER[3].hint}
        result={results.correction}
        action={
          <Button
            size="sm"
            onClick={() =>
              void runSimple<CorrectionCheck>(
                'correction',
                () => diag.diagnosticsCorrection(),
                (check) => ({ status: check.status, summary: check.summary, details: check }),
              )
            }
            disabled={busy !== null}
          >
            Run
          </Button>
        }
      />

      <CheckCard
        id="exclusion"
        title={ORDER[4].title}
        hint={ORDER[4].hint}
        result={results.exclusion}
        action={
          <Button
            size="sm"
            onClick={() => void runExclusion(appChoice || null)}
            disabled={busy !== null}
          >
            Check app
          </Button>
        }
      >
        <div className="mt-3 flex flex-wrap items-end gap-3">
          <div className="flex flex-col gap-1 text-[11px] text-[var(--nf-color-text-secondary)]">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void runExclusion(null)}
              disabled={busy !== null}
            >
              List apps playing audio
            </Button>
          </div>
          <SelectField
            label="App to check"
            value={appChoice}
            options={appCandidates.map((app) => ({ value: app.identifier, label: app.name }))}
            onChange={setAppChoice}
          />
        </div>
      </CheckCard>

      <CheckCard
        id="survey"
        title={ORDER[5].title}
        hint={ORDER[5].hint}
        result={results.survey}
        action={
          <Button
            size="sm"
            onClick={() =>
              void runSimple<SurveyCheck>(
                'survey',
                () => diag.diagnosticsSurveyRoundtrip(),
                (check) => ({ status: check.status, summary: check.summary, details: check }),
              )
            }
            disabled={busy !== null}
          >
            Run
          </Button>
        }
      />

      <CheckCard
        id="phone"
        title={ORDER[6].title}
        hint={ORDER[6].hint}
        result={results.phone}
        action={
          <Button
            size="sm"
            onClick={() =>
              void runSimple<PhoneLinkCheck>(
                'phone',
                () => diag.diagnosticsPhoneLink(),
                (check) => ({ status: check.status, summary: check.summary, details: check }),
              )
            }
            disabled={busy !== null}
          >
            Run
          </Button>
        }
      />

      <section className="nf-card flex flex-col gap-3 p-5" aria-labelledby="hardware-export-title">
        <div>
          <p className="nf-eyebrow">Report</p>
          <h3 id="hardware-export-title" className="mt-1 text-[14px] font-semibold">
            Export report
          </h3>
          <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            Saves one .zip file: the check results, your recent logs, crash reports and system
            details. Everything in it is redacted, and it stays on this computer until you attach it
            to an issue. The home folder appears as ~. Nothing is uploaded.
          </p>
        </div>
        <div className="flex flex-wrap items-end gap-2">
          {!isTauri && (
            // Browser preview only: there is no native Save panel to ask.
            <label className="flex min-w-[260px] flex-1 flex-col gap-1 text-[11px] text-[var(--nf-color-text-secondary)]">
              Report file (.zip)
              <input
                type="text"
                aria-label="Report path"
                value={reportPath}
                spellCheck={false}
                onChange={(event) => setReportPath(event.target.value)}
                className="nf-field h-8 px-3.5 font-mono text-[12px]"
              />
            </label>
          )}
          <Button
            size="sm"
            onClick={() => void exportReport()}
            disabled={!isTauri && !reportPath.trim()}
          >
            Export report…
          </Button>
          <Button variant="secondary" size="sm" onClick={() => void reportOnGitHub()}>
            Report on GitHub
          </Button>
        </div>
        {exported && (
          <div className="flex flex-col gap-1 text-[11px]" data-testid="report-exported">
            <p>
              Saved {exported.path}. Overall: {exported.overall}. Attach this file to your GitHub
              issue; the form does not include logs.
            </p>
            {exported.leftOut.length > 0 && (
              <p className="text-[var(--nf-color-text-secondary)]">
                Older logs were left out to keep the zip under 25 MB: {exported.leftOut.join(', ')}.
              </p>
            )}
          </div>
        )}
      </section>
    </div>
  )
}
