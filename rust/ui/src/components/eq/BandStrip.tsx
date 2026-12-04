import { Plus } from 'lucide-react'
import { describeBand } from '@/components/EqGraph'
import { formatDb, usesGain } from '@/lib/eq'
import { cn } from '@/lib/utils'
import { FILTER_TYPES, type ParametricBand } from '@/types'

interface BandStripProps {
  bands: ParametricBand[]
  selected: number | null
  canAdd: boolean
  onSelect: (index: number) => void
  onAdd: () => void
}

function formatFrequency(hz: number): string {
  return hz >= 1000 ? `${Number((hz / 1000).toFixed(1))} kHz` : `${Math.round(hz)} Hz`
}

/** One card per band under the graph; selecting a card selects its node. */
export function BandStrip({ bands, selected, canAdd, onSelect, onAdd }: BandStripProps) {
  return (
    <div className="flex gap-2 overflow-x-auto pb-1" role="group" aria-label="Bands">
      {bands.map((band, index) => {
        const isSelected = selected === index
        return (
          <button
            key={index}
            type="button"
            aria-pressed={isSelected}
            aria-label={describeBand(band, index)}
            data-testid={`band-card-${index}`}
            onClick={() => onSelect(index)}
            className={cn(
              'flex w-[104px] shrink-0 flex-col items-start gap-0.5 rounded-panel border p-2.5 text-left font-mono tabular-nums transition-colors',
              isSelected
                ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                : 'border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
              !band.enabled && 'opacity-50',
            )}
          >
            <span className="flex items-center gap-1.5 text-[10px] text-[var(--nf-color-text-tertiary)]">
              {index + 1}
              <span className="rounded-chip border border-[var(--nf-color-border-default)] px-1 text-[10px]">
                {FILTER_TYPES.find((type) => type.value === band.kind)?.label ?? band.kind}
              </span>
            </span>
            <span className="text-[13px] font-semibold text-foreground">
              {formatFrequency(band.frequencyHz)}
            </span>
            <span className="text-[11px] text-[var(--nf-color-text-secondary)]">
              {usesGain(band.kind) ? `${band.gainDb > 0 ? '+' : ''}${formatDb(band.gainDb)} dB` : '—'}
            </span>
            <span className="text-[10px] text-[var(--nf-color-text-tertiary)]">
              Q {band.q.toFixed(1)}
            </span>
          </button>
        )
      })}
      <button
        type="button"
        aria-label="New band"
        disabled={!canAdd}
        onClick={onAdd}
        className="flex w-11 shrink-0 items-center justify-center rounded-panel border border-dashed border-[var(--nf-color-border-default)] text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)] disabled:opacity-45"
      >
        <Plus className="h-4 w-4" aria-hidden="true" />
      </button>
    </div>
  )
}
