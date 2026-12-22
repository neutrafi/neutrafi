import { useEffect, useRef, useState } from 'react'
import { Panel, KV, Segmented, FieldLabel, Details, SeriesLegend, type StepProps } from './shared'
import { AlertTriangle, Check, Loader2, Sparkles } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { NumberInput } from '@/components/ui/number-input'
import { Slider } from '@/components/ui/slider'
import { ResponseCurve } from '@/components/ResponseCurve'
import { channelDelayFor, curveSummary, strengthCorrection } from '@/lib/survey'
import { phoneWithoutFile } from '@/lib/survey/surveyMic'
import {
  MIC_RANGE_HZ,
  MIN_AMOUNT,
  STRENGTH_PRESETS,
  automaticRange,
  correctionRange,
  type StrengthPreset,
  validateCorrectionRange,
} from '@/lib/strength'

/* ------------------------------------------------------------------ */
/* Step 9 — Design                                                    */
/* ------------------------------------------------------------------ */

/** "3" for the caps line, "1.5" when the preset halves a dB. */
function dbLabel(value: number): string {
  return Number.isInteger(value) ? String(value) : value.toFixed(1)
}

export function DesignStep({ state, engine }: StepProps) {
  const busy = state.busy === 'design'
  // The last filter stays on the page while the next one is designed.
  const [lastDesign, setLastDesign] = useState(state.design)
  if (state.design && state.design !== lastDesign) setLastDesign(state.design)
  const design = state.design ?? (busy ? lastDesign : null)
  const correction = state.draft.correction
  const setCorrection = (patch: Partial<typeof correction>) => {
    engine.setCorrection(patch)
    // A design under way starts over by itself when a setting changes.
    if (engine.getState().busy === null) void engine.designCorrection()
  }
  // The step opens on a filter, not on an empty chart.
  const openedRef = useRef(false)
  useEffect(() => {
    if (openedRef.current || state.busy !== null) return
    openedRef.current = true
    if (!state.design) void engine.designCorrection()
  }, [engine, state.busy, state.design])
  // Strong uses the most the designer allows.
  const strong = STRENGTH_PRESETS.strong
  const amount = Math.max(MIN_AMOUNT, correction.amount)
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
  const automatic = automaticRange(state.draft)
  const range = correctionRange(state.draft)
  const rangeKey = `${range.minHz}-${range.maxHz}`
  const [rangeEdit, setRangeEdit] = useState<{
    key: string
    from: string
    to: string
    error: string | null
  } | null>(null)
  const rangeFrom = rangeEdit?.key === rangeKey ? rangeEdit.from : String(range.minHz)
  const rangeTo = rangeEdit?.key === rangeKey ? rangeEdit.to : String(range.maxHz)
  const rangeError = rangeEdit?.key === rangeKey ? rangeEdit.error : null

  const editRange = (from: string, to: string) =>
    setRangeEdit({ key: rangeKey, from, to, error: rangeError })

  // Runs on Enter or when a field loses focus, so half-typed numbers design nothing.
  const commitRange = () => {
    const next = { minHz: Number(rangeFrom), maxHz: Number(rangeTo) }
    const error = validateCorrectionRange(next, automatic)
    setRangeEdit({ key: rangeKey, from: rangeFrom, to: rangeTo, error })
    if (error !== null || (next.minHz === range.minHz && next.maxHz === range.maxHz)) return
    const isAutomatic = next.minHz === automatic.minHz && next.maxHz === automatic.maxHz
    setCorrection({ rangeHz: isAutomatic ? null : next })
  }

  const resetRange = () => {
    setRangeEdit({
      key: rangeKey,
      from: String(automatic.minHz),
      to: String(automatic.maxHz),
      error: null,
    })
    setCorrection({ rangeHz: null })
  }
  const micName =
    state.draft.importedMic?.model ||
    state.inputs.find((device) => device.uid === state.draft.setup.inputUid)?.name ||
    state.draft.setup.input ||
    '—'
  const micValue =
    micName === '—'
      ? '—'
      : `${micName} · ${state.draft.importedMic ? 'calibrated' : 'uncalibrated'}`
  return (
    <div className="space-y-4">
      <div className="grid gap-4 md:grid-cols-3" role="group" aria-label="Correction strength">
        {(Object.keys(STRENGTH_PRESETS) as StrengthPreset[]).map((preset) => {
          const values = STRENGTH_PRESETS[preset]
          const pressed = correction.strength === preset
          return (
            <button
              key={preset}
              type="button"
              aria-label={values.label}
              aria-pressed={pressed}
              data-testid={`strength-choice-${preset}`}
              onClick={() => setCorrection(strengthCorrection(preset))}
              className="nf-tile flex flex-col !rounded-card p-4 text-left"
            >
              <span className="flex items-center gap-2">
                <span className="nf-radio" data-checked={pressed} aria-hidden="true">
                  {pressed && <Check className="h-2.5 w-2.5" />}
                </span>
                <span className="text-[14px] font-semibold">{values.label}</span>
                {preset === 'normal' && (
                  <span className="nf-badge !h-5 !px-2 !text-[10.5px] ml-auto">Default</span>
                )}
              </span>
              <span
                className="mt-2 flex flex-1 flex-col gap-2"
                data-testid={pressed ? 'strength-description' : undefined}
              >
                <span className="text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                  {values.description}
                </span>
                <span className="mt-auto font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                  Up to +{dbLabel(values.maxBoostDb)} dB boost, −{dbLabel(values.maxCutDb)} dB cut
                </span>
              </span>
            </button>
          )
        })}
      </div>

      <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
        <Panel title="Predicted at your seat" right={STRENGTH_PRESETS[correction.strength].label}>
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
                  <p className="mb-1 flex items-center justify-between font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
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
              measured={design?.before ?? []}
              target={design?.target ?? []}
              response={design?.after ?? []}
              height={224}
              showLegend={false}
              ariaLabel="Predicted before and after response against the target"
              summary={design?.after ? `Predicted. ${curveSummary(design.after)}` : undefined}
            />
          )}
          {state.draft.setup.channelMode === 'both' && (
            <p>Summed response · correction applies to both channels</p>
          )}
          <div data-testid="design-legend">
            <SeriesLegend
              items={[
                { label: 'Predicted', colour: 'var(--nf-color-chart-series-corrected)' },
                { label: 'Target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
                { label: 'Measured', colour: 'var(--nf-color-chart-series-measured)' },
              ]}
            />
          </div>
          {busy && (
            <p
              role="status"
              className="mt-3 flex items-center gap-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]"
            >
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              Designing the correction. The previous filter stays active.
            </p>
          )}
        </Panel>

        <Panel title="Correction range">
          <dl>
            <KV label="Range" value={rangeText(range)} />
            <KV label="Mic" value={micValue} />
          </dl>
          <RangeLine
            phoneWithoutFile={phoneWithoutFile(state.draft)}
            phoneMic={state.draft.setup.micSource === 'phone'}
            calibrated={state.draft.importedMic != null}
            fullRange={correction.fullRange === true}
            range={range}
            onFullRange={(fullRange) => {
              const nextAutomatic = fullRange ? MIC_RANGE_HZ.calibrated : MIC_RANGE_HZ.phoneBass
              const keepRange =
                correction.rangeHz != null &&
                validateCorrectionRange(correction.rangeHz, nextAutomatic) === null
              setCorrection(keepRange ? { fullRange } : { fullRange, rangeHz: null })
            }}
          />
          <Details summary="Advanced" testId="strength-advanced">
            <div className="grid grid-cols-2 gap-2">
              {[
                {
                  id: 'design-boost',
                  label: 'Boost',
                  min: 0,
                  max: strong.maxBoostDb,
                  // The designer has one boost limit for the whole range.
                  value: Math.min(correction.boostLfDb, correction.boostHfDb),
                  set: (db: number) => setCorrection({ boostLfDb: db, boostHfDb: db }),
                },
                {
                  id: 'design-cut',
                  label: 'Cut',
                  min: -strong.maxCutDb,
                  max: 0,
                  value: correction.cutDb,
                  set: (db: number) => setCorrection({ cutDb: db }),
                },
              ].map(({ id, label, min, max, value, set }) => (
                <div key={id}>
                  <FieldLabel htmlFor={id}>{label}</FieldLabel>
                  <div className="mt-1 flex items-center gap-1">
                    <NumberInput
                      id={id}
                      min={min}
                      max={max}
                      step={0.5}
                      value={Math.min(max, Math.max(min, value))}
                      onCommit={set}
                      className="h-8 font-mono text-[11px]"
                    />
                    <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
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
                <span className="font-mono text-[11px]">{amount}%</span>
              </div>
              <Slider
                id="design-amount"
                className="mt-2"
                min={MIN_AMOUNT}
                max={100}
                step={5}
                value={[amount]}
                onValueChange={([value]) => setCorrection({ amount: value })}
                thumbLabel="Correction amount"
              />
              <p className="mt-1 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                How far the filter moves the sound toward the target.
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
                <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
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
                <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  {canAlign
                    ? `Measured L−R ${arrivalDifference.toFixed(2)} ms`
                    : arrivalDifference == null
                      ? 'Needs a wired microphone and the loopback cable as timing.'
                      : 'The measured difference is over 20 ms.'}
                </p>
                {canAlign && (
                  <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">{`Left ${alignment.left.toFixed(2)} ms · Right ${alignment.right.toFixed(2)} ms`}</p>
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
                    {
                      value: 'minimum',
                      label:
                        design?.latencyMs != null
                          ? `Minimum ${design.latencyMs.toFixed(1)} ms`
                          : 'Minimum',
                    },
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
            <div className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-3">
              <p className="nf-label text-[11px]">Range</p>
              <div className="mt-1 flex flex-wrap items-center gap-2">
                <Input
                  type="number"
                  aria-label="Range from in Hz"
                  min={20}
                  max={20_000}
                  step={1}
                  value={rangeFrom}
                  onChange={(event) => editRange(event.target.value, rangeTo)}
                  onBlur={commitRange}
                  onKeyDown={(event) => event.key === 'Enter' && commitRange()}
                  className="h-8 w-[100px] font-mono text-[11px]"
                  data-testid="range-from"
                />
                <span className="text-[11px] text-[var(--nf-color-text-secondary)]">to</span>
                <Input
                  type="number"
                  aria-label="Range to in Hz"
                  min={20}
                  max={20_000}
                  step={1}
                  value={rangeTo}
                  onChange={(event) => editRange(rangeFrom, event.target.value)}
                  onBlur={commitRange}
                  onKeyDown={(event) => event.key === 'Enter' && commitRange()}
                  className="h-8 w-[100px] font-mono text-[11px]"
                  data-testid="range-to"
                />
                <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                  Hz
                </span>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={resetRange}
                  disabled={correction.rangeHz == null}
                  data-testid="range-reset"
                >
                  Reset to automatic
                </Button>
              </div>
              {rangeError && (
                <p
                  role="alert"
                  data-testid="range-error"
                  className="mt-1 text-[11px] leading-4 text-[var(--nf-color-feedback-danger)]"
                >
                  {rangeError}
                </p>
              )}
              <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Automatic follows the mics: calibrated 20 Hz–10 kHz, phone without a file 20–350 Hz.
              </p>
            </div>
          </Details>
        </Panel>
      </div>

      <Panel title="Result" right={design ? `${design.bands} bands · IIR` : 'not designed'}>
        <dl data-testid="design-summary">
          {design?.latencyMs != null && (
            <KV label="Latency" value={`${design.latencyMs.toFixed(1)} ms`} />
          )}
          <KV label="Safety gain" value={design ? `${design.safetyGainDb.toFixed(1)} dB` : '—'} />
          <KV label="Max boost" value={design ? `+${design.maxBoostDb.toFixed(1)} dB` : '—'} />
          <KV
            label="Not corrected"
            value={
              !design
                ? '—'
                : design.abstainedHz
                  ? `${design.abstainedHz[0]}–${design.abstainedHz[1]} Hz`
                  : 'none'
            }
            warn={Boolean(design?.abstainedHz)}
          />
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
        </dl>
        {!design && (
          <Button
            size="sm"
            className="mt-3"
            onClick={() => void engine.designCorrection()}
            disabled={busy}
          >
            <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
            {busy ? 'Designing…' : 'Design correction'}
          </Button>
        )}
      </Panel>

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
                        className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[11px] text-[var(--nf-color-text-secondary)]"
                      >
                        {band.channel === 'left' ? 'L ' : band.channel === 'right' ? 'R ' : ''}
                        {band.hz.toFixed(0)} Hz · {band.gainDb.toFixed(1)} dB · Q{' '}
                        {band.q.toFixed(1)}
                      </span>
                    ))}
                  </div>
                </Details>
                <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  Caps are enforced on the summed correction. Narrow nulls are not filled: they get
                  at most 0.25 dB.
                </p>
              </div>
            </div>
          </Panel>
        </div>
      )}
    </div>
  )
}

function rangeText({ minHz, maxHz }: { minHz: number; maxHz: number }) {
  const hz = (value: number) => (value >= 1000 ? `${value / 1000} kHz` : `${value} Hz`)
  return maxHz < 1000 ? `${minHz}–${maxHz} Hz` : `${hz(minHz)}–${hz(maxHz)}`
}

/** The range the correction covers, set by the mics that measured (plan W11). */
function RangeLine({
  phoneWithoutFile,
  phoneMic,
  calibrated,
  fullRange,
  range,
  onFullRange,
}: {
  phoneWithoutFile: boolean
  phoneMic: boolean
  calibrated: boolean
  fullRange: boolean
  range: { minHz: number; maxHz: number }
  onFullRange: (fullRange: boolean) => void
}) {
  return (
    <>
      <p
        className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
        data-testid="strength-range"
      >
        {phoneWithoutFile && !fullRange
          ? phoneMic && !calibrated
            ? 'Phone mic without a calibration file: correction stays in the bass.'
            : 'A phone without a calibration file measured some spots: correction stays in the bass.'
          : calibrated && !phoneWithoutFile
            ? 'Your mic has a calibration file, so correction covers the full range.'
            : `Corrects ${rangeText(range)}.`}
      </p>
      {phoneWithoutFile && (
        <>
          <div className="mt-2 flex items-start gap-2">
            <Checkbox
              id="design-full-range"
              checked={fullRange}
              onCheckedChange={(value) => onFullRange(value === true)}
            />
            <label htmlFor="design-full-range" className="text-[11px] leading-4">
              Use full range
            </label>
          </div>
          <div
            className="nf-notice mt-2 flex items-start gap-2 px-3 py-2"
            data-tone="warning"
            role="note"
          >
            <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <p className="text-[11px] leading-4">
              Phone mics vary above 350 Hz. Full range can make the sound worse.
            </p>
          </div>
        </>
      )}
    </>
  )
}
