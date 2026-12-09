import { Panel, KV, ProgressBar, type StepProps } from './shared'
import { Play } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { LevelMeter } from '@/components/calibrate/LevelMeter'
import { type LevelState } from '@/lib/survey'
import { setMockLevelScenario } from '@/lib/measureApi'
import { isTauri } from '@/lib/api'

/* ------------------------------------------------------------------ */
/* Step 3 — Level & noise                                             */
/* ------------------------------------------------------------------ */

export function LevelStep({ state, engine }: StepProps) {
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
          className="nf-notice mt-3 px-3.5 py-2.5 text-[12px] leading-[18px]"
          data-testid="level-guidance"
          data-tone={reading.state === 'good' ? 'live' : 'warning'}
          role="status"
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
          <KV
            label="Signal vs noise"
            value={`${reading.snrDb.toFixed(0)} dB`}
            warn={reading.snrDb < 20}
          />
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
            <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Pick the level state the mock burst should report. The desktop app reads the real
              input instead.
            </p>
            <div className="nf-segmented mt-2 flex-wrap" role="group" aria-label="Mock level">
              {states.map((item) => (
                <button
                  key={item.value}
                  type="button"
                  aria-pressed={state.level.state === item.value}
                  onClick={() => {
                    setMockLevelScenario(item.value)
                    engine.setLevelState(item.value)
                  }}
                  className="nf-segment"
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
