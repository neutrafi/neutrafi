import { Plus } from 'lucide-react'
import { describeBand, signedDb } from '@/components/EqGraph'
import { usesGain } from '@/lib/eq'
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
    <div
      className="-mx-1 flex gap-2.5 overflow-x-auto px-1 pb-1 pt-0.5"
      role="group"
      aria-label="Bands"
    >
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
              'nf-well flex w-[114px] shrink-0 flex-col items-start px-3 pb-2.5 pt-2 text-left tabular-nums',
              !band.enabled && 'opacity-50',
            )}
          >
            <span className="flex items-center gap-1.5 text-[11px] font-bold text-[var(--nf-color-text-tertiary)]">
              {index + 1}
              <span className="nf-tag">
                {FILTER_TYPES.find((type) => type.value === band.kind)?.label ?? band.kind}
              </span>
            </span>
            <span className="mt-2 text-[15px] font-semibold leading-5 text-foreground">
              {formatFrequency(band.frequencyHz)}
            </span>
            <span
              className={cn(
                'text-[13px] font-semibold leading-[18px]',
                isSelected ? 'text-foreground' : 'text-[var(--nf-color-text-secondary)]',
              )}
            >
              {usesGain(band.kind) ? `${signedDb(band.gainDb)} dB` : '—'}
            </span>
            <span className="text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Q {band.q.toFixed(1)}
            </span>
          </button>
        )
      })}
      <button
        type="button"
        aria-label="Add band"
        title="Add band"
        disabled={!canAdd}
        onClick={onAdd}
        className="flex min-h-[96px] w-12 shrink-0 items-center justify-center rounded-panel border border-[color-mix(in_srgb,var(--nf-color-text-primary)_22%,transparent)] text-[var(--nf-color-text-secondary)] transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground disabled:opacity-45"
      >
        <Plus className="h-5 w-5" aria-hidden="true" />
      </button>
    </div>
  )
}
