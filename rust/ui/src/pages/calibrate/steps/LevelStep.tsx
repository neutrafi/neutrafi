import { useMemo, useState, type ReactNode } from 'react'
import {
  AudioWaveform,
  Check,
  CircleAlert,
  Info,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  TriangleAlert,
  Volume2,
  type LucideIcon,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { LevelMeter } from '@/components/calibrate/LevelMeter'
import { Details, Hint, Panel, ProgressBar, type StepProps } from './shared'
import {
  afterTest,
  levelPrompts,
  micGainKind,
  micSensitivityDb,
  seatSplDb,
  testLevelDbfs,
  type AfterTestCase,
  type LevelPromptId,
} from '@/lib/levelPrompts'
import { loadMicLibrary } from '@/lib/micLibrary'
// eslint-disable-next-line no-restricted-imports -- browser preview level scenario selector
import { setMockLevelScenario } from '@/lib/mock'
import { type LevelReading, type LevelState } from '@/lib/survey'
import { isTauri } from '@/lib/api'
import { cn } from '@/lib/utils'

/* ------------------------------------------------------------------ */
/* Step 3 — Level & noise                                             */
/* ------------------------------------------------------------------ */

type Tone = 'neutral' | 'live' | 'info' | 'warning' | 'danger'

const TONE: Record<Tone, { bg: string; fg: string }> = {
  neutral: {
    bg: 'var(--nf-color-feedback-neutral-surface)',
    fg: 'var(--nf-color-text-secondary)',
  },
  live: { bg: 'var(--nf-color-feedback-live-surface)', fg: 'var(--nf-color-feedback-live)' },
  info: { bg: 'var(--nf-color-feedback-info-surface)', fg: 'var(--nf-color-feedback-info)' },
  warning: {
    bg: 'var(--nf-color-feedback-warning-surface)',
    fg: 'var(--nf-color-feedback-warning)',
  },
  danger: { bg: 'var(--nf-color-feedback-danger-surface)', fg: 'var(--nf-color-feedback-danger)' },
}

const PROMPTS: Record<
  LevelPromptId,
  { eyebrow: string; title: string; body: string; Icon: LucideIcon; tone: Tone }
> = {
  volume: {
    eyebrow: 'Sit at your main seat',
    title: 'Set your speakers to the volume you usually listen at.',
    body: "Use your computer's volume and any knob on your amplifier. Neutrafi measures at the level you listen.",
    Icon: Volume2,
    tone: 'neutral',
  },
  gain: {
    eyebrow: 'Interface mics only',
    title: 'Set the mic gain on your interface so the meter stays green while the test plays.',
    body: 'USB mics and phones have fixed gain, so they skip this.',
    Icon: SlidersHorizontal,
    tone: 'neutral',
  },
  test: {
    eyebrow: 'Test sound',
    title: 'Playing a test sound…',
    body: 'A short burst of noise plays from both speakers. Stay still and quiet.',
    Icon: AudioWaveform,
    tone: 'neutral',
  },
}

/**
 * The after-test card copy. A null title means the card names a measured
 * level instead. A fixed-gain mic that clips gets a quieter test sound (and
 * quieter sweeps) by itself; only at the quietest test level does the card ask
 * the person to move the mic or turn the speakers down.
 */
const AFTER: Record<
  AfterTestCase,
  { title: string | null; body: string; Icon: LucideIcon; tone: Tone }
> = {
  clipInterface: {
    title: 'Lower the mic gain',
    body: 'The mic was overloaded. Turn the gain down a little.',
    Icon: TriangleAlert,
    tone: 'warning',
  },
  clipLowered: {
    title: 'Test level lowered',
    body: 'The mic was overloaded, so the test now plays quieter.',
    Icon: Info,
    tone: 'info',
  },
  clipFixed: {
    // The test is already at its quietest, so the person moves the mic or
    // turns the speakers down.
    title: 'Move the mic back',
    body: 'The mic was overloaded. Move it a little further from the speaker or turn the speakers down.',
    Icon: TriangleAlert,
    tone: 'warning',
  },
  quietInterface: {
    title: 'Raise the mic gain',
    body: 'The test was too quiet to measure the bass.',
    Icon: TriangleAlert,
    tone: 'warning',
  },
  quietFixed: {
    title: 'Turn the speakers up a little',
    body: 'The test was too quiet to measure the bass.',
    Icon: TriangleAlert,
    tone: 'warning',
  },
  noisy: {
    title: 'The room is noisy',
    body: 'Something is noisy (fan, AC, traffic?). Quiet it, or keep going. A sweep the noise spoils is refused.',
    Icon: TriangleAlert,
    tone: 'warning',
  },
  processed: {
    title: 'The microphone changes the sound',
    body: 'Turn off noise suppression, echo cancellation and automatic gain for it, or go back and choose another microphone. Then test again.',
    Icon: TriangleAlert,
    tone: 'warning',
  },
  loud: {
    title: null,
    body: 'That is louder than 85 dB, which is not safe for long. Turn the speakers down.',
    Icon: CircleAlert,
    tone: 'danger',
  },
  good: {
    title: null,
    body: 'Your level is good for measuring.',
    Icon: Check,
    tone: 'live',
  },
}

/** The raw meter bands the level check reports on. */
const RAW_BANDS = [
  { key: 'full', label: 'Full band' },
  { key: 'low', label: '20–200 Hz' },
  { key: 'mid', label: '200 Hz–2 kHz' },
  { key: 'high', label: '2–20 kHz' },
] as const

const LEVEL_SCENARIOS: ReadonlyArray<{ value: LevelState; label: string }> = [
  { value: 'too-quiet', label: 'Too quiet' },
  { value: 'good', label: 'Good' },
  { value: 'clipping', label: 'Clipping' },
  { value: 'noisy', label: 'Noisy' },
  { value: 'processed', label: 'Changes the sound' },
]

export function LevelStep({ state, engine }: StepProps) {
  const busy = state.busy === 'level'
  const kind = micGainKind(state.draft, state.inputs)
  const prompts = levelPrompts(kind)
  const [prompt, setPrompt] = useState<LevelPromptId | 'result'>('volume')
  const [result, setResult] = useState<{
    id: AfterTestCase
    reading: LevelReading
    splDb: number | null
  } | null>(null)
  const [failed, setFailed] = useState(false)
  const [scenario, setScenario] = useState<LevelState>('good')
  const sensitivity = useMemo(() => micSensitivityDb(state.draft, loadMicLibrary()), [state.draft])
  const live = state.levelLive !== null
  const reading: LevelReading | null =
    state.level === null
      ? null
      : live
        ? { ...state.level, levelDb: state.levelLive as number }
        : state.level
  const meterLabel =
    state.levelLive !== null
      ? `${state.levelLive.toFixed(0)} dBFS`
      : reading !== null
        ? `${reading.levelDb.toFixed(0)} dBFS`
        : 'Not checked yet'

  const runTest = async () => {
    setFailed(false)
    const before = engine.getState().level
    await engine.checkLevel()
    const next = engine.getState()
    const done = next.level
    if (next.error) {
      setFailed(true)
      return
    }
    if (done === null || done === before) {
      // Stopped: an earlier result stays, else the test can be started again.
      setPrompt(result ? 'result' : prompts[prompts.length - 2])
      return
    }
    const splDb = seatSplDb(done, sensitivity)
    setResult({ id: afterTest(done, kind, splDb, next.levelLowered), reading: done, splDb })
    setPrompt('result')
  }
  const startTest = () => {
    setPrompt('test')
    void runTest()
  }
  const advance = () => {
    const nextPrompt = prompts[prompts.indexOf(prompt as LevelPromptId) + 1]
    if (!nextPrompt) return
    if (nextPrompt === 'test') startTest()
    else setPrompt(nextPrompt)
  }

  const showingResult = prompt === 'result' && result !== null
  const micName = state.draft.setup.input || 'No input'
  const micNote = kind === 'interface' ? micName : `${micName} · fixed gain`
  const rowCurrent = prompt === 'volume' ? 0 : prompt === 'gain' ? 1 : prompt === 'test' ? 2 : 3
  const rows = [
    { label: 'Listening volume', sub: 'Computer volume and amplifier', skipped: false },
    {
      label: 'Mic gain',
      sub: kind === 'interface' ? 'Interface mics only' : 'Skipped: this mic has fixed gain',
      skipped: kind !== 'interface',
    },
    {
      label: 'Test sound',
      sub: `Fixed level, about −${Math.abs(testLevelDbfs(state.draft))} dBFS`,
      skipped: false,
    },
  ]

  return (
    <div>
      <div className="grid gap-4 lg:grid-cols-[minmax(0,1.75fr)_minmax(0,1fr)]">
        <div
          data-testid={showingResult ? 'level-result' : 'level-prompt'}
          data-case={showingResult ? result?.id : undefined}
          data-prompt={showingResult ? undefined : prompt}
        >
          {showingResult ? (
            <PromptCard
              eyebrow="Test result"
              title={resultTitle(result)}
              Icon={AFTER[result.id].Icon}
              tone={AFTER[result.id].tone}
            >
              {result.id !== 'good' || result.splDb !== null ? (
                <p className="mt-3 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
                  {AFTER[result.id].body}
                </p>
              ) : null}
              <div className="mt-5 flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  onClick={startTest}
                  disabled={busy}
                  data-testid="level-test-again"
                >
                  <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                  Test again
                </Button>
                {result.id === 'noisy' && (
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => engine.setLevelState('good')}
                    disabled={busy}
                    data-testid="level-keep-going"
                  >
                    Keep going
                  </Button>
                )}
              </div>
              {result.id === 'good' && (
                <Details summary="Advanced · Raw meter" testId="level-raw-meter">
                  <RawMeter reading={result.reading} />
                </Details>
              )}
            </PromptCard>
          ) : (
            <PromptCard
              eyebrow={PROMPTS[prompt as LevelPromptId].eyebrow}
              title={PROMPTS[prompt as LevelPromptId].title}
              Icon={PROMPTS[prompt as LevelPromptId].Icon}
              tone={PROMPTS[prompt as LevelPromptId].tone}
            >
              <p className="mt-3 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
                {PROMPTS[prompt as LevelPromptId].body}
              </p>
              {prompt === 'gain' && (
                <div className="mt-5">
                  <Button
                    size="sm"
                    onClick={() => void engine.checkLevel()}
                    disabled={
                      busy || state.permission !== 'authorized' || !state.draft.setup.inputUid
                    }
                    data-testid="check-level"
                  >
                    <Play className="h-3.5 w-3.5" aria-hidden="true" />
                    Play test sound
                  </Button>
                  {busy && <StopTest onStop={() => void engine.cancelCapture()} />}
                  {!busy && (state.permission !== 'authorized' || !state.draft.setup.inputUid) && (
                    <p className="nf-meta mt-2">
                      {state.permission !== 'authorized'
                        ? 'Allow microphone access first.'
                        : 'Choose a microphone input first.'}
                    </p>
                  )}
                  <div className="mt-4">
                    <MeterLabel label="Mic level" value={meterLabel} />
                    <LevelMeter reading={reading} busy={busy} />
                  </div>
                </div>
              )}
              {prompt === 'test' && (
                <div className="mt-5">
                  <MeterLabel label="Progress" value={`${Math.round(state.progress)}%`} />
                  <ProgressBar value={state.progress} label="Level check" />
                  <div className="mt-4">
                    <MeterLabel label="Mic level" value={meterLabel} />
                    <LevelMeter reading={reading} busy={busy} />
                  </div>
                  <Hint>The test plays at a fixed level.</Hint>
                  {busy && <StopTest onStop={() => void engine.cancelCapture()} />}
                  {failed && (
                    <div className="mt-3">
                      <Hint warn>
                        The test could not run. Check the microphone, then try again.
                      </Hint>
                      <Button
                        size="sm"
                        className="mt-2"
                        onClick={startTest}
                        data-testid="level-test-again"
                      >
                        <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                        Test again
                      </Button>
                      {state.draft.setup.micSource === 'phone' && (
                        <>
                          <Hint>The phone checks the level only while live locating runs.</Hint>
                          <Button
                            variant="secondary"
                            size="sm"
                            className="mt-2"
                            onClick={() => engine.setLevelState('good')}
                            data-testid="level-skip-phone"
                          >
                            Continue without a level check
                          </Button>
                        </>
                      )}
                    </div>
                  )}
                </div>
              )}
              {prompt !== 'test' && (
                <div className="mt-5">
                  <Button size="sm" onClick={advance} disabled={busy} data-testid="level-next">
                    Next
                  </Button>
                </div>
              )}
            </PromptCard>
          )}
        </div>

        <div data-testid="level-steps">
          <Panel title="Levels" right={micNote}>
            <ol className="space-y-4">
              {rows.map((row, index) => {
                const badge =
                  index < rowCurrent ? 'done' : index === rowCurrent ? 'current' : 'todo'
                return (
                  <li key={row.label} className="flex gap-3">
                    <StepBadge index={index} state={badge} />
                    <div>
                      <p
                        className={cn(
                          'text-[13px] font-semibold leading-5',
                          row.skipped && 'text-[var(--nf-color-text-tertiary)]',
                        )}
                      >
                        {row.label}
                      </p>
                      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                        {row.sub}
                      </p>
                    </div>
                  </li>
                )
              })}
            </ol>
            <div className="nf-notice mt-4 flex items-start gap-2 px-3.5 py-2.5">
              <ShieldCheck
                className="mt-0.5 h-3.5 w-3.5 shrink-0"
                style={{ color: 'var(--nf-color-feedback-info)' }}
                aria-hidden="true"
              />
              <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                The test follows your volume setting. At the same setting it is quieter than most
                music.
              </p>
            </div>
          </Panel>
        </div>
      </div>

      {!isTauri && (
        <Panel title="Browser preview" className="nf-mock-only mt-4">
          <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Pick the level state the mock burst should report. The desktop app reads the real input
            instead.
          </p>
          <div className="nf-segmented mt-2 flex-wrap" role="group" aria-label="Mock level">
            {LEVEL_SCENARIOS.map((item) => (
              <button
                key={item.value}
                type="button"
                aria-pressed={scenario === item.value}
                onClick={() => {
                  setMockLevelScenario(item.value)
                  setScenario(item.value)
                }}
                className="nf-segment"
              >
                {item.label}
              </button>
            ))}
          </div>
        </Panel>
      )}
    </div>
  )
}

/** The SPL line when the mic is calibrated; the plain line otherwise. */
function resultTitle(result: { id: AfterTestCase; splDb: number | null }): string {
  const copy = AFTER[result.id]
  if (copy.title) return copy.title
  if (result.id === 'loud') return `${Math.round(result.splDb as number)} dB at your seat`
  return result.splDb !== null
    ? `${Math.round(result.splDb)} dB at your seat (comfortable: 70–80 dB)`
    : 'Your level is good for measuring.'
}

function PromptCard({
  eyebrow,
  title,
  Icon,
  tone,
  children,
}: {
  eyebrow: string
  title: string
  Icon: LucideIcon
  tone: Tone
  children: ReactNode
}) {
  const colors = TONE[tone]
  return (
    <Panel>
      <span
        className="flex h-[52px] w-[52px] items-center justify-center rounded-[16px]"
        style={{ background: colors.bg, color: colors.fg }}
      >
        <Icon className="h-6 w-6" aria-hidden="true" />
      </span>
      <p className="nf-eyebrow mt-3.5">{eyebrow}</p>
      <h2 className="mt-1.5 text-[22px] font-semibold leading-[28px] tracking-[-0.3px]">{title}</h2>
      {children}
    </Panel>
  )
}

function StopTest({ onStop }: { onStop: () => void }) {
  return (
    <Button variant="ghost" size="sm" className="mt-2" onClick={onStop} data-testid="stop-test">
      <Pause className="h-3 w-3" aria-hidden="true" />
      Stop test
    </Button>
  )
}

function MeterLabel({ label, value }: { label: string; value: string }) {
  return (
    <div className="mb-2 flex items-baseline justify-between gap-2">
      <span className="text-[12.5px] font-semibold">{label}</span>
      <span className="font-mono text-[12px] text-[var(--nf-color-text-secondary)]">{value}</span>
    </div>
  )
}

function StepBadge({ index, state }: { index: number; state: 'done' | 'current' | 'todo' }) {
  const active = state !== 'todo'
  return (
    <span
      className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-[11px] font-semibold"
      style={{
        background: active ? 'var(--accent)' : 'var(--nf-color-feedback-neutral-surface)',
        color: active ? 'var(--accent-fg)' : 'var(--nf-color-text-tertiary)',
      }}
      aria-hidden="true"
    >
      {state === 'done' ? <Check className="h-3 w-3" /> : index + 1}
    </span>
  )
}

function RawMeter({ reading }: { reading: LevelReading }) {
  const bands = reading.bands
  const rows = RAW_BANDS.map(({ key, label }) => {
    const band = bands?.[key]
    return [
      label,
      band ? band.rmsDbfs.toFixed(1) : '—',
      band ? band.peakDbfs.toFixed(1) : '—',
      band && band.noiseFloorDbfs !== null ? band.noiseFloorDbfs.toFixed(0) : '—',
    ]
  })
  return (
    <table className="w-full text-[12px]">
      <thead>
        <tr className="text-left text-[11px] text-[var(--nf-color-text-secondary)]">
          <th scope="col" className="py-1.5 font-semibold">
            Band
          </th>
          <th scope="col" className="py-1.5 font-semibold">
            RMS (dBFS)
          </th>
          <th scope="col" className="py-1.5 font-semibold">
            Peak (dBFS)
          </th>
          <th scope="col" className="py-1.5 font-semibold">
            Noise floor (dBFS)
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row[0]} className="border-t border-[var(--nf-color-border-subtle)]">
            <td className="py-1.5">{row[0]}</td>
            <td className="py-1.5 font-mono tabular-nums">{row[1]}</td>
            <td className="py-1.5 font-mono tabular-nums">{row[2]}</td>
            <td className="py-1.5 font-mono tabular-nums">{row[3]}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}
