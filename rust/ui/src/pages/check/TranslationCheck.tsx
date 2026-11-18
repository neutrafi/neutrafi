import { useCallback, useEffect, useMemo, useState } from 'react'
import { AlertTriangle, ArrowLeft, Check, ChevronLeft, ChevronRight, Link2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import {
  COMPARE_LEVEL_MATCH_DB,
  MAX_TRANSLATION_DEVICES,
  TRANSLATION_DEVICES,
  activeTranslationDevice,
  cycleTranslationDevice,
  toggleTranslationDevice,
} from '@/lib/checkMock'
import { cn } from '@/lib/utils'

/** S-CHK-TRANSLATION — device cards, provenance, level-matched cycling. */
export function TranslationCheck({ onExit }: { onExit: () => void }) {
  const [selection, setSelection] = useState<string[]>(['laptop'])
  const [activeIndex, setActiveIndex] = useState(0)
  const [offsetDb, setOffsetDb] = useState(0)
  const [message, setMessage] = useState<string | null>(null)
  const [relinked, setRelinked] = useState(false)

  const active = activeTranslationDevice(selection, activeIndex)
  const broken = active?.broken ?? false

  const select = (id: string) => {
    const device = TRANSLATION_DEVICES.find((candidate) => candidate.id === id)
    if (device?.broken && !relinked) {
      setMessage('That user file is missing. Relink it before emulating.')
      return
    }
    const result = toggleTranslationDevice(selection, id)
    setSelection(result.selection)
    setMessage(result.message)
    if (result.selection.length > 0) setActiveIndex(0)
  }

  const cycle = useCallback(
    (direction: 1 | -1) => {
      if (selection.length === 0) return
      setActiveIndex((current) => cycleTranslationDevice(selection, current, direction))
      setOffsetDb(0)
    },
    [selection],
  )

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null
      const editable =
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName) ||
          target.closest('[role="slider"]'))
      if (event.key === 'Escape') {
        event.preventDefault()
        onExit()
        return
      }
      if (editable) return
      if (event.key === 'ArrowRight') {
        event.preventDefault()
        if (selection.length > 0) cycle(1)
      }
      if (event.key === 'ArrowLeft') {
        event.preventDefault()
        if (selection.length > 0) cycle(-1)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [cycle, onExit, selection.length])

  const matchLabel = useMemo(() => {
    if (offsetDb === 0) return `Level match ✓ ${COMPARE_LEVEL_MATCH_DB.toFixed(1)} dB`
    return `Manual offset ${offsetDb > 0 ? '+' : ''}${offsetDb.toFixed(1)} dB`
  }, [offsetDb])

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="ghost" size="sm" onClick={onExit}>
          <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Check
        </Button>
        <div className="ml-auto flex items-center gap-2">
          <span className="rounded-full bg-[var(--nf-color-feedback-live-surface)] px-2.5 py-1 font-mono text-[9px] text-[var(--nf-color-feedback-live)]">
            {matchLabel}
          </span>
          <Button variant="secondary" size="sm" onClick={onExit}>
            Exit
          </Button>
        </div>
      </div>

      <h1 className="mt-2 text-[28px] font-semibold leading-9 tracking-[-0.03em]">
        Translation Check
      </h1>
      <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        Pick up to {MAX_TRANSLATION_DEVICES} playback systems. Cards state provenance: built-in
        models are original parametric approximations, not measured devices. Your files stay local.
      </p>

      {message && (
        <p
          role="status"
          className="mt-3 flex items-center gap-1.5 rounded-field border border-[var(--nf-color-feedback-warning)] bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-2 text-[10px] text-[var(--nf-color-feedback-warning)]"
        >
          <AlertTriangle className="h-3 w-3" aria-hidden="true" />
          {message}
        </p>
      )}

      <div className="mt-4 grid grid-cols-2 gap-3 md:grid-cols-4">
        {TRANSLATION_DEVICES.map((device) => {
          const selected = selection.includes(device.id) && !(device.broken && !relinked)
          const isBroken = Boolean(device.broken && !relinked)
          return (
            <div
              key={device.id}
              className={cn(
                'flex min-h-[108px] flex-col rounded-panel border bg-[var(--nf-color-surface-raised)] p-3',
                selected
                  ? 'border-2 border-[var(--accent)]'
                  : 'border border-[var(--nf-color-border-default)]',
                isBroken && 'border-[var(--nf-color-feedback-warning)]',
              )}
            >
              <button
                type="button"
                aria-pressed={selected}
                aria-disabled={isBroken}
                onClick={() => select(device.id)}
                className="flex flex-1 flex-col text-left"
              >
                <span className="flex items-center justify-between gap-1">
                  <span className="text-[12px] font-semibold">{device.name}</span>
                  {selected && (
                    <Check className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                  )}
                </span>
                <span className="mt-1 font-mono text-[8px] uppercase tracking-wide text-[var(--nf-color-text-tertiary)]">
                  {device.provenance === 'built-in' ? 'Built-in model' : 'Your file'}
                </span>
                <span className="mt-1 text-[9px] leading-4 text-[var(--nf-color-text-secondary)]">
                  {isBroken ? 'Missing file' : device.summary}
                </span>
              </button>
              {isBroken && (
                <Button
                  className="mt-2 self-start"
                  variant="secondary"
                  size="xs"
                  onClick={() => {
                    setRelinked(true)
                    setMessage('File relinked. Select the card to emulate it.')
                  }}
                >
                  <Link2 className="h-3 w-3" aria-hidden="true" />
                  Relink
                </Button>
              )}
            </div>
          )
        })}
      </div>

      <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,0.8fr)]">
        <section className="nf-card p-4" aria-labelledby="translation-now-title">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <div>
              <p className="nf-eyebrow">Now hearing</p>
              <h2 id="translation-now-title" className="mt-1 text-[17px] font-semibold">
                {active ? active.name : 'Nothing selected'}
              </h2>
            </div>
            <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
              {selection.length} of {MAX_TRANSLATION_DEVICES} active
            </span>
          </div>
          <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            {active
              ? broken
                ? 'Relink the user file to hear this emulation.'
                : 'Emulation is level-matched on the first cycle. A 30 ms crossfade avoids clicks.'
              : 'Pick at least one device to enable cycling.'}
          </p>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => cycle(-1)}
              disabled={selection.length === 0}
            >
              <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
              Prev
            </Button>
            <Button
              size="sm"
              onClick={() => cycle(1)}
              disabled={selection.length === 0}
              aria-describedby={selection.length === 0 ? 'translation-empty-reason' : undefined}
            >
              Next
              <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setOffsetDb(0)
                setMessage(null)
              }}
              disabled={selection.length === 0}
            >
              Match level
            </Button>
            {selection.length === 0 && (
              <span
                id="translation-empty-reason"
                className="font-mono text-[9px] text-[var(--nf-color-feedback-warning)]"
              >
                Pick at least one device
              </span>
            )}
          </div>
          <div className="mt-4">
            <div className="flex items-baseline justify-between">
              <label className="text-[11px] font-medium" htmlFor="translation-offset">
                Emulation level
              </label>
              <span className="font-mono text-[10px] tabular-nums">
                {offsetDb > 0 ? '+' : ''}
                {offsetDb.toFixed(1)} dB
              </span>
            </div>
            <Slider
              id="translation-offset"
              className="mt-2"
              min={-6}
              max={6}
              step={0.1}
              value={[offsetDb]}
              onValueChange={([value]) => setOffsetDb(value)}
              thumbLabel="Emulation level offset"
            />
            <p className="mt-1 font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
              Default auto-match ±0.5 dB. Double-click reset in the full build; Match level here.
            </p>
          </div>
        </section>

        <section className="nf-card p-4" aria-labelledby="translation-provenance-title">
          <p className="nf-eyebrow">Provenance</p>
          <h2 id="translation-provenance-title" className="mt-1 text-[15px] font-semibold">
            {active?.provenance === 'your-file' ? 'Your file' : 'Built-in model'}
          </h2>
          <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            {active?.detail ??
              'Built-ins are original parametric approximations, not vendor curves. No third-party data is bundled.'}
          </p>
          <dl className="mt-3 space-y-1.5">
            {selection.map((id) => {
              const device = TRANSLATION_DEVICES.find((candidate) => candidate.id === id)
              if (!device) return null
              return (
                <div
                  key={id}
                  className="flex items-baseline justify-between gap-2 border-b border-[var(--nf-color-border-subtle)] pb-1 last:border-b-0"
                >
                  <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">
                    {device.name}
                  </dt>
                  <dd className="font-mono text-[8px] uppercase text-[var(--nf-color-text-tertiary)]">
                    {device.provenance === 'built-in' ? 'built-in' : 'your file'}
                  </dd>
                </div>
              )
            })}
          </dl>
          <p className="mt-3 text-[9px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Exiting restores the un-emulated path with a 30 ms fade. The saved profile is untouched.
          </p>
        </section>
      </div>
    </div>
  )
}
