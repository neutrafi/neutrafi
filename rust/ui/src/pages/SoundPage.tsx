import { useState } from 'react'
import { CircleCheck } from 'lucide-react'
import { EqWorkspace, type EqWorkspaceProps } from '@/components/eq/EqWorkspace'
import { NotHeardNotice } from '@/components/NotHeardNotice'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { presetById, TARGET_PRESETS, type TargetPresetId, type TargetValues } from '@/lib/target'
import { RoomTargetSection } from '@/components/target/RoomTargetSection'
import type { Profile, ResponsePoint } from '@/types'
import { cn } from '@/lib/utils'

type SoundPageProps = Omit<EqWorkspaceProps, 'targetPreset' | 'onTarget'> & {
  view: 'eq' | 'target'
  onViewChange: (view: 'eq' | 'target') => void
  targetPreset: TargetPresetId
  targetValues: TargetValues
  targetPoints: ResponsePoint[]
  targetDirty: boolean
  profileName: string
  onTargetPreset: (id: TargetPresetId) => void
  onTargetValues: (values: TargetValues) => void
  onSaveTarget: () => Promise<void>
  /** The active profile; a room profile gets the room target library. */
  activeProfile?: Profile | null
  onRoomProfile?: (profile: Profile) => void
  /** Why the saved EQ could not be read; the EQ editor is not shown then. */
  eqLoadError?: string | null
  onRetryEqLoad?: () => void
}

export function SoundPage({
  snapshot,
  busy,
  view,
  onViewChange,
  targetPreset,
  targetValues,
  targetPoints,
  targetDirty,
  profileName,
  onTargetPreset,
  onTargetValues,
  onSaveTarget,
  activeProfile,
  onRoomProfile,
  eqLoadError,
  onRetryEqLoad,
  ...workspace
}: SoundPageProps) {
  const [saveState, setSaveState] = useState<'idle' | 'saving' | 'saved' | 'error'>('idle')
  const [saveError, setSaveError] = useState('')

  const saveTarget = async () => {
    setSaveState('saving')
    setSaveError('')
    try {
      await onSaveTarget()
      setSaveState('saved')
    } catch (error) {
      setSaveState('error')
      setSaveError(error instanceof Error ? error.message : String(error))
    }
  }

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">EQ</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            One signal path · EQ and target shape the same Correction
          </p>
        </div>
        <div className="flex items-center gap-3 pt-1">
          <div className="nf-segmented nf-segmented-md" role="group" aria-label="EQ view">
            <button
              type="button"
              className="nf-segment"
              aria-pressed={view === 'eq'}
              onClick={() => onViewChange('eq')}
            >
              User EQ
            </button>
            <button
              type="button"
              className="nf-segment"
              aria-pressed={view === 'target'}
              onClick={() => onViewChange('target')}
            >
              Target
            </button>
          </div>
        </div>
      </div>

      <NotHeardNotice
        effect={
          view === 'eq'
            ? 'your EQ is not heard. You can still edit it'
            : 'this target is not heard. You can still change it'
        }
      />

      {view === 'eq' && eqLoadError ? (
        <section
          role="alert"
          className="nf-card mt-5 flex flex-col gap-3 p-5"
          data-testid="eq-load-error"
        >
          <p className="text-[14px] font-semibold">Your EQ could not be loaded.</p>
          <p className="text-[12px] text-[var(--nf-color-text-secondary)]">{eqLoadError}</p>
          <div>
            <Button onClick={() => onRetryEqLoad?.()}>Retry</Button>
          </div>
        </section>
      ) : view === 'eq' ? (
        <EqWorkspace
          snapshot={snapshot}
          busy={busy}
          targetPreset={targetPreset}
          onTarget={(id) => {
            onTargetPreset(id)
            onViewChange('target')
          }}
          {...workspace}
        />
      ) : activeProfile?.correction.mode === 'room' && onRoomProfile ? (
        <RoomTargetSection profile={activeProfile} onProfile={onRoomProfile} />
      ) : (
        <div className="mt-5 flex flex-col gap-4">
          <section className="nf-card p-5" aria-labelledby="target-presets-title">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div>
                <p className="nf-eyebrow">Target</p>
                <h2
                  id="target-presets-title"
                  className="mt-1 flex items-center gap-2 text-[17px] font-semibold"
                >
                  {presetById(targetPreset).name}
                  <span
                    data-testid="target-state-chip"
                    data-state={targetDirty ? 'auditioning' : 'saved'}
                    className={targetDirty ? 'nf-badge' : 'nf-tag'}
                    data-tone={targetDirty ? 'measuring' : undefined}
                  >
                    {targetDirty && <span className="nf-badge-dot" aria-hidden="true" />}
                    {targetDirty ? 'Auditioning' : 'Saved'}
                  </span>
                </h2>
              </div>
              <span className="nf-meta text-[12px]">105 Hz shelf · 1 kHz tilt · 10 kHz shelf</span>
            </div>

            <div
              className="mt-4 grid gap-2 sm:grid-cols-2 xl:grid-cols-4"
              role="group"
              aria-label="Target presets"
            >
              {TARGET_PRESETS.map((preset) => {
                const selected = preset.id === targetPreset
                return (
                  <button
                    key={preset.id}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => onTargetPreset(preset.id)}
                    className="nf-well flex min-h-[76px] flex-col items-start gap-1 p-3 text-left"
                  >
                    <span className="flex w-full items-center justify-between gap-2">
                      <span className="text-[13px] font-semibold text-[var(--nf-color-text-primary)]">
                        {preset.name}
                      </span>
                      {selected && (
                        <CircleCheck
                          className="h-4 w-4 shrink-0 text-[var(--nf-color-text-primary)]"
                          aria-hidden="true"
                        />
                      )}
                    </span>
                    <span className="text-[11.5px] leading-4 text-[var(--nf-color-text-secondary)]">
                      {preset.description}
                    </span>
                  </button>
                )
              })}
            </div>

            <div className="mt-4">
              <ResponseCurve
                response={targetPoints}
                height={260}
                showLegend={false}
                ariaLabel="Target curve"
              />
            </div>
            <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
              <span className="nf-meta">
                0 dB at 1 kHz · client-computed from Neutrafi coefficients
              </span>
              <span className="nf-meta">
                {targetValues.earGainDb > 0
                  ? `Ear gain +${targetValues.earGainDb.toFixed(1)} dB @ 3 kHz`
                  : 'No ear-gain bell'}
              </span>
            </div>
          </section>

          <section className="nf-card p-5" aria-labelledby="target-fine-title">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <p className="nf-eyebrow">Fine tune</p>
                <h2 id="target-fine-title" className="mt-1 text-[17px] font-semibold">
                  Bass · Tilt · Treble
                </h2>
              </div>
            </div>

            <div className="mt-4 grid gap-4 md:grid-cols-3">
              <FineTune
                label="Bass"
                value={targetValues.bassDb}
                min={0}
                max={12}
                step={0.5}
                onChange={(bassDb) => onTargetValues({ ...targetValues, bassDb })}
                format={(value) => `+${value.toFixed(1)} dB`}
                hint="105 Hz low shelf · Q 0.70"
              />
              <FineTune
                label="Tilt"
                value={targetValues.tiltDb}
                min={-9}
                max={0}
                step={0.5}
                onChange={(tiltDb) => onTargetValues({ ...targetValues, tiltDb })}
                format={(value) => `−${Math.abs(value).toFixed(1)} dB @ 20k`}
                hint="1 kHz-anchored tilt"
              />
              <FineTune
                label="Treble"
                value={targetValues.trebleDb}
                min={-3}
                max={3}
                step={0.5}
                onChange={(trebleDb) => onTargetValues({ ...targetValues, trebleDb })}
                format={(value) => `${value > 0 ? '+' : ''}${value.toFixed(1)} dB`}
                hint="10 kHz high shelf · Q 0.70"
              />
            </div>

            <p className="mt-4 border-t border-[var(--nf-ink-line)] pt-3 text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Our own parametric Preference curve, generated from Neutrafi coefficients. No
              published target points are bundled. The curve is not a lab-accurate measurement.
            </p>
          </section>

          <div
            data-testid="target-save-bar"
            className="nf-card sticky bottom-3 z-10 flex flex-wrap items-center justify-between gap-3 !bg-[var(--nf-color-surface-overlay)] px-5 py-3 backdrop-blur-xl"
          >
            <div className="min-w-0">
              <p className="text-[13px] font-semibold">
                {targetDirty ? 'Auditioning · not saved' : `Saved · ${profileName}`}
              </p>
              <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
                {targetDirty
                  ? `Save to keep this target in ${profileName}, or switch preset to keep auditioning.`
                  : 'This target is stored in the active profile.'}
              </p>
              {((saveState === 'saved' && !targetDirty) || saveState === 'error') && (
                <p
                  role={saveState === 'error' ? 'alert' : 'status'}
                  className={cn(
                    'mt-0.5 text-[11px]',
                    saveState === 'error'
                      ? 'text-[var(--nf-color-feedback-danger)]'
                      : 'text-[var(--nf-color-feedback-live)]',
                  )}
                >
                  {saveState === 'error'
                    ? `Could not save: ${saveError}`
                    : `Saved to ${profileName}.`}
                </p>
              )}
            </div>
            <Button
              onClick={() => void saveTarget()}
              disabled={!targetDirty || saveState === 'saving'}
            >
              {saveState === 'saving' ? 'Saving…' : 'Save to profile'}
            </Button>
          </div>
        </div>
      )}
    </div>
  )
}

function FineTune({
  label,
  value,
  min,
  max,
  step,
  onChange,
  format,
  hint,
}: {
  label: string
  value: number
  min: number
  max: number
  step: number
  onChange: (value: number) => void
  format: (value: number) => string
  hint: string
}) {
  return (
    <div className="nf-well p-4">
      <div className="flex items-baseline justify-between gap-2">
        <label className="text-[13px] font-semibold" htmlFor={`target-${label.toLowerCase()}`}>
          {label}
        </label>
        <span className="text-[13px] font-semibold tabular-nums text-foreground">
          {format(value)}
        </span>
      </div>
      <Slider
        id={`target-${label.toLowerCase()}`}
        min={min}
        max={max}
        step={step}
        value={[value]}
        onValueChange={([next]) => onChange(next)}
        thumbLabel={label}
        className="mt-3"
      />
      <p className="nf-meta mt-2.5">{hint}</p>
    </div>
  )
}
