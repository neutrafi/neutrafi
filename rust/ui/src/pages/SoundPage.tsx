import { useReducer, useRef, useState } from 'react'
import { Check, RotateCcw } from 'lucide-react'
import { ApoPanel } from '@/components/ApoPanel'
import { GraphicEq } from '@/components/GraphicEq'
import { EqGraph, EqGraphHelp } from '@/components/EqGraph'
import { EqInspector } from '@/components/EqInspector'
import { PreampPanel } from '@/components/PreampPanel'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { suggestedPreamp, defaultBand } from '@/lib/eq'
import { canAddBand, EQ_LIMITS, selectionReducer } from '@/lib/eqGraph'
import { presetById, TARGET_PRESETS, type TargetPresetId, type TargetValues } from '@/lib/target'
import type { GlobalEq, ResponsePoint, UiState } from '@/types'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { cn } from '@/lib/utils'

interface SoundPageProps {
  snapshot: UiState
  busy: boolean
  view: 'eq' | 'target'
  onViewChange: (view: 'eq' | 'target') => void
  onReset: () => void
  onPreamp: (value: number) => void
  onGraphicBand: (index: number, gainDb: number) => void
  onBand: (index: number, patch: Partial<GlobalEq['parametric']['bands'][number]>) => void
  onPreviewBand: (index: number, patch: Partial<GlobalEq['parametric']['bands'][number]>) => void
  onCommitBands: () => void
  onAddBand: (band?: GlobalEq['parametric']['bands'][number]) => void
  onRemoveBand: (index: number) => void
  onApplyApo: (text: string) => Promise<void>
  onExportApo: () => Promise<string>
  targetPreset: TargetPresetId
  targetValues: TargetValues
  targetPoints: ResponsePoint[]
  targetDirty: boolean
  profileName: string
  onTargetPreset: (id: TargetPresetId) => void
  onTargetValues: (values: TargetValues) => void
  onSaveTarget: () => Promise<void>
}

export function SoundPage({
  snapshot,
  busy,
  view,
  onViewChange,
  onReset,
  onPreamp,
  onGraphicBand,
  onBand,
  onPreviewBand,
  onCommitBands,
  onAddBand,
  onRemoveBand,
  onApplyApo,
  onExportApo,
  targetPreset,
  targetValues,
  targetPoints,
  targetDirty,
  profileName,
  onTargetPreset,
  onTargetValues,
  onSaveTarget,
}: SoundPageProps) {
  const { settings } = snapshot
  const systemAudio = useSystemAudio()
  const suggestion = suggestedPreamp(settings)
  const [saveState, setSaveState] = useState<'idle' | 'saving' | 'saved' | 'error'>('idle')
  const [saveError, setSaveError] = useState('')
  const [selection, dispatchSelection] = useReducer(selectionReducer, { selected: null })
  const graphRef = useRef<HTMLDivElement>(null)
  const bands = settings.parametric.bands
  const selected =
    selection.selected !== null && selection.selected < bands.length
      ? selection.selected
      : bands.length > 0
        ? 0
        : null

  const addBand = (band = defaultBand()) => {
    if (!canAddBand(bands.length)) return
    onAddBand(band)
    dispatchSelection({ type: 'added', index: bands.length })
  }

  const removeBand = (index: number) => {
    onRemoveBand(index)
    dispatchSelection({ type: 'removed', index, remaining: bands.length - 1 })
    // Keep keyboard users on the graph: focus the neighbouring node.
    requestAnimationFrame(() => {
      const nodes = graphRef.current?.querySelectorAll<HTMLElement>('[data-band-index]')
      if (!nodes || nodes.length === 0) return
      nodes[Math.min(index, nodes.length - 1)]?.focus()
    })
  }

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
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Sound</h1>
          <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            One signal path · EQ and target shape the same Correction
          </p>
        </div>
        <div className="flex items-center gap-3">
          <div className="nf-segmented" role="group" aria-label="Sound view">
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

      {view === 'eq' ? (
        <div className="mt-5">
          <main className="overflow-hidden rounded-card border border-[var(--nf-color-border-default)] bg-card">
            <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_350px]">
              <section className="p-5">
                <div className="flex items-baseline justify-between gap-3">
                  <h2 className="text-[13px] font-medium tracking-[-0.01em]">Response</h2>
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="nf-meta">
                      {snapshot.stageCount} stages · {(snapshot.sampleRate / 1000).toFixed(0)} kHz
                    </span>
                    {systemAudio.audio.running && (
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={busy || systemAudio.busy}
                        onClick={() => void systemAudio.restart()}
                      >
                        Apply live
                      </Button>
                    )}
                    <Button variant="ghost" size="sm" disabled={busy} onClick={onReset}>
                      <RotateCcw className="h-3 w-3" aria-hidden="true" />
                      Reset
                    </Button>
                  </div>
                </div>
                <div className="mt-3" ref={graphRef}>
                  <EqGraph
                    settings={settings}
                    response={snapshot.response}
                    selected={selected}
                    onSelect={(index) => dispatchSelection({ type: 'select', index })}
                    onPreview={onPreviewBand}
                    onCommit={onCommitBands}
                    onAdd={addBand}
                    onRemove={removeBand}
                    height={300}
                  />
                </div>
                <div className="mt-2">
                  <EqGraphHelp />
                </div>
              </section>

              <aside className="flex flex-col divide-y divide-[var(--nf-color-border-subtle)] border-t border-[var(--nf-color-border-subtle)] lg:border-l lg:border-t-0">
                <EqInspector
                  band={selected === null ? null : bands[selected]}
                  index={selected ?? 0}
                  count={bands.length}
                  maxBands={EQ_LIMITS.maxBands}
                  onChange={onBand}
                  onRemove={removeBand}
                  onAdd={() => addBand()}
                />
                <PreampPanel
                  preampDb={settings.preampDb}
                  suggestedDb={snapshot.suggestedPreampDb || suggestion}
                  onChange={onPreamp}
                  onAuto={() => onPreamp(suggestion)}
                />
              </aside>
            </div>

            <details
              className="group border-t border-[var(--nf-color-border-subtle)]"
              data-testid="eq-advanced"
            >
              <summary className="flex cursor-pointer list-none items-center justify-between gap-3 px-5 py-3 text-[13px] font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring [&::-webkit-details-marker]:hidden">
                <span>Import / Advanced</span>
                <span className="nf-meta">Graphic EQ · Equalizer APO text</span>
              </summary>
              <div className="grid grid-cols-1 divide-y divide-[var(--nf-color-border-subtle)] border-t border-[var(--nf-color-border-subtle)] lg:grid-cols-[minmax(0,1fr)_350px] lg:divide-x lg:divide-y-0">
                <GraphicEq settings={settings.graphic} enabled onChange={onGraphicBand} />
                <ApoPanel onApply={onApplyApo} onExport={onExportApo} />
              </div>
            </details>
          </main>
        </div>
      ) : (
        <div className="mt-5 flex flex-col gap-4">
          <section className="nf-card p-5" aria-labelledby="target-presets-title">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div>
                <p className="nf-eyebrow">Target curve</p>
                <h2
                  id="target-presets-title"
                  className="mt-1 flex items-center gap-2 text-[17px] font-semibold"
                >
                  {presetById(targetPreset).name}
                  <span
                    data-testid="target-state-chip"
                    data-state={targetDirty ? 'auditioning' : 'saved'}
                    className={cn(
                      'rounded-chip border px-1.5 py-0.5 font-mono text-[10px] font-medium',
                      targetDirty
                        ? 'border-[var(--accent)] bg-[var(--accent-subtle)] text-[var(--accent-subtle-fg)]'
                        : 'border-[var(--nf-color-border-default)] text-[var(--nf-color-text-secondary)]',
                    )}
                  >
                    {targetDirty ? 'Auditioning' : 'Saved'}
                  </span>
                </h2>
              </div>
              <span className="nf-meta">105 Hz shelf · 1 kHz tilt · 10 kHz shelf</span>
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
                    className={cn(
                      'flex min-h-[72px] flex-col items-start gap-1 rounded-panel border p-3 text-left transition-colors',
                      selected
                        ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                        : 'border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-base)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                    )}
                  >
                    <span className="flex w-full items-center justify-between gap-2">
                      <span
                        className={cn(
                          'text-[12px] font-semibold',
                          selected
                            ? 'text-[var(--accent-subtle-fg)]'
                            : 'text-[var(--nf-color-text-primary)]',
                        )}
                      >
                        {preset.name}
                      </span>
                      {selected && (
                        <Check className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                      )}
                    </span>
                    <span className="text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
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
              <span className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                0 dB at 1 kHz · client-computed from Neutrafi coefficients
              </span>
              <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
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
                <h2 id="target-fine-title" className="mt-1 text-[15px] font-semibold">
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

            <p className="mt-4 border-t border-[var(--nf-color-border-subtle)] pt-3 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
              Our own parametric Preference curve, generated from Neutrafi coefficients. No
              published target points are bundled. The curve is not a lab-accurate measurement.
            </p>
          </section>

          <div
            data-testid="target-save-bar"
            className="sticky bottom-3 z-10 flex flex-wrap items-center justify-between gap-3 rounded-card border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] px-4 py-3 shadow-overlay"
          >
            <div className="min-w-0">
              <p className="text-[12px] font-semibold">
                {targetDirty ? 'Auditioning · not saved' : `Saved · ${profileName}`}
              </p>
              <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
                {targetDirty
                  ? `Save to keep this target in ${profileName}, or switch preset to keep auditioning.`
                  : 'This target is stored in the active profile.'}
              </p>
              {((saveState === 'saved' && !targetDirty) || saveState === 'error') && (
                <p
                  role={saveState === 'error' ? 'alert' : 'status'}
                  className={cn(
                    'mt-0.5 font-mono text-[10px]',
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
              size="sm"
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
    <div className="rounded-panel border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] p-3">
      <div className="flex items-baseline justify-between gap-2">
        <label className="text-[11px] font-medium" htmlFor={`target-${label.toLowerCase()}`}>
          {label}
        </label>
        <span className="font-mono text-[10px] tabular-nums text-foreground">{format(value)}</span>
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
      <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">{hint}</p>
    </div>
  )
}
