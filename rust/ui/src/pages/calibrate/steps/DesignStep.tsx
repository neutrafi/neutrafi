import {
  Panel,
  KV,
  ProgressBar,
  Segmented,
  FieldLabel,
  Details,
  SeriesLegend,
  type StepProps,
} from './shared'
import { Sparkles } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import { ResponseCurve } from '@/components/ResponseCurve'
import { channelDelayFor, mockRoomCurve, strengthCorrection } from '@/lib/survey'
import { MIC_RANGE_HZ, STRENGTH_PRESETS, micRangeFor, type StrengthPreset } from '@/lib/strength'

/* ------------------------------------------------------------------ */
/* Step 9 — Design                                                    */
/* ------------------------------------------------------------------ */

export function DesignStep({ state, engine }: StepProps) {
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
      <Panel title="Strength" right={STRENGTH_PRESETS[correction.strength].label}>
        <Segmented
          label="Correction strength"
          value={correction.strength}
          options={(Object.keys(STRENGTH_PRESETS) as StrengthPreset[]).map((preset) => ({
            value: preset,
            label: STRENGTH_PRESETS[preset].label,
          }))}
          onChange={(preset) => setCorrection(strengthCorrection(preset))}
        />
        <p
          className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
          data-testid="strength-description"
        >
          {STRENGTH_PRESETS[correction.strength].description} Up to +
          {STRENGTH_PRESETS[correction.strength].maxBoostDb} dB boost, −
          {STRENGTH_PRESETS[correction.strength].maxCutDb} dB cut,{' '}
          {STRENGTH_PRESETS[correction.strength].maxBands} bands.
        </p>
        <RangeLine
          phoneWithoutFile={state.draft.setup.micSource === 'phone' && !state.draft.importedMic}
          fullRange={correction.fullRange === true}
          range={MIC_RANGE_HZ[micRangeFor(state.draft)]}
          onFullRange={(fullRange) => setCorrection({ fullRange })}
        />
      </Panel>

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
          <span className="inline-flex items-center gap-1 font-mono text-[11px] text-[var(--nf-color-feedback-warning)]">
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
          <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            Abstention zones are hatched, not silently omitted.
          </span>
        </div>
        {busy && (
          <div className="mt-3">
            <ProgressBar value={state.progress} label="Design progress" />
            <p className="mt-1 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
              Solving band {Math.max(1, Math.round((state.progress / 100) * 14))} of 14 · previous
              filter stays active.
            </p>
          </div>
        )}
      </Panel>

      <div className="grid gap-4 lg:grid-cols-2">
        <Panel title="Advanced" right="optional">
          <Details summary="Limits, amount and latency" testId="strength-advanced">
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
                <span className="font-mono text-[11px]">{correction.amount}%</span>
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
              <p className="mt-1 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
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
                    : 'Requires a measured L/R difference of at most 20 ms.'}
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
                      label: design ? `Minimum ${design.latencyMs.toFixed(1)} ms` : 'Minimum',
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
          </Details>
        </Panel>

        <Panel title="Result" right={design ? `${design.bands} bands · IIR` : 'not designed'}>
          <div className="flex items-baseline gap-2">
            <span className="font-mono text-[24px] font-medium tabular-nums">
              {design ? design.latencyMs.toFixed(1) : '—'}
            </span>
            <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
              ms latency
            </span>
            <span className="ml-auto rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[11px]">
              Minimum phase
            </span>
          </div>
          <dl className="mt-2" data-testid="design-summary">
            <KV label="Safety gain" value={design ? `${design.safetyGainDb.toFixed(1)} dB` : '—'} />
            <KV label="Max boost" value={design ? `+${design.maxBoostDb.toFixed(1)} dB` : '—'} />
            <KV
              label="Abstained"
              value={
                !design
                  ? '—'
                  : design.abstainedHz
                    ? `${design.abstainedHz[0]}–${design.abstainedHz[1]} Hz`
                    : 'none'
              }
              warn={Boolean(design?.abstainedHz)}
            />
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
          </dl>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button size="sm" onClick={() => void engine.designCorrection()} disabled={busy}>
              <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
              {busy ? 'Designing…' : design ? 'Redesign' : 'Design correction'}
            </Button>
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

function rangeText({ minHz, maxHz }: { minHz: number; maxHz: number }) {
  const hz = (value: number) => (value >= 1000 ? `${value / 1000} kHz` : `${value} Hz`)
  return `${hz(minHz)}–${hz(maxHz)}`
}

/** The range the correction covers, set by the mic (plan W11). */
function RangeLine({
  phoneWithoutFile,
  fullRange,
  range,
  onFullRange,
}: {
  phoneWithoutFile: boolean
  fullRange: boolean
  range: { minHz: number; maxHz: number }
  onFullRange: (fullRange: boolean) => void
}) {
  return (
    <div className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-2">
      <p className="text-[11px] leading-4" data-testid="strength-range">
        Corrects {rangeText(range)}
        {phoneWithoutFile && !fullRange ? ': the bass, where a phone mic is reliable.' : '.'}
      </p>
      {phoneWithoutFile && (
        <label className="mt-1.5 flex cursor-pointer items-start gap-2">
          <Checkbox
            checked={fullRange}
            onCheckedChange={(value) => onFullRange(value === true)}
            aria-label="Correct the full range"
          />
          <span className="text-[11px] leading-4">
            Correct the full range
            {fullRange && (
              <span className="block text-[var(--nf-color-feedback-warning)]">
                Without a calibration file a phone mic can be several dB off above the bass, so
                treble filters may make things worse.
              </span>
            )}
          </span>
        </label>
      )}
    </div>
  )
}
