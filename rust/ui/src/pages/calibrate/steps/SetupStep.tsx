import { Panel, KV, Hint, Segmented, FieldLabel, type StepProps } from './shared'
import { AlertTriangle, Check } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { BUDGET_BY_ID, QUICK_POINTS, SURVEY_BUDGETS } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 1 — Setup                                                     */
/* ------------------------------------------------------------------ */

export function SetupStep({ state, engine }: StepProps) {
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
          className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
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
              <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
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
                  className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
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
            className="nf-select ml-2 h-8 min-w-[100px]"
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
          <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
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
                        ? 'Loopback reference selected. Timing is measured with each capture.'
                        : draft.setup.timing === 'acoustic'
                          ? 'Acoustic reference selected. Timing is measured with each capture.'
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
                <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  {detail}
                </p>
              </div>
            </li>
          ))}
        </ul>
        <p className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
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
              className="nf-select mt-1 h-8 w-full"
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
            className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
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
            <p className="mt-1.5 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
              {BUDGET_BY_ID[draft.budget].note} You can stop after 3 points.
            </p>
          </div>
        )}
      </Panel>
    </div>
  )
}
