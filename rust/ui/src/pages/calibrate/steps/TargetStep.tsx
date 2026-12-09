import { Panel, Hint, type StepProps } from './shared'
import { useMemo, useState } from 'react'
import { Check } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { ResponseCurve } from '@/components/ResponseCurve'
import { mockRoomCurve } from '@/lib/survey'
import {
  TARGET_PRESETS,
  roomTargetValues,
  targetResponsePoints,
  type TargetPresetId,
} from '@/lib/target'

/* ------------------------------------------------------------------ */
/* Step 8 — Target                                                    */
/* ------------------------------------------------------------------ */

export function TargetStep({ state, engine }: StepProps) {
  const [editing, setEditing] = useState(false)
  const target = useMemo(
    () => targetResponsePoints(roomTargetValues(state.draft.targetValues)),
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
              className="nf-tile flex min-h-[62px] flex-col items-start gap-0.5 p-3 text-left"
            >
              <span className="flex w-full items-center justify-between gap-2">
                <span className="text-[11px] font-semibold">{preset.name}</span>
                {selected && (
                  <Check className="h-3 w-3 text-[var(--nf-accent-ink)]" aria-hidden="true" />
                )}
              </span>
              <span className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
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
          className="nf-tile flex min-h-[62px] flex-col items-start gap-0.5 !border-dashed p-3 text-left opacity-60"
        >
          <span className="text-[11px] font-semibold">Learned</span>
          <span className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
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
          <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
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
                  <span className="font-mono text-[11px] tabular-nums">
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
        <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Preference is our own parametric curve (105 Hz low shelf, 1 kHz tilt, 10 kHz treble). It
          does not copy published Harman/AutoEq points.
        </p>
      )}
    </div>
  )
}
