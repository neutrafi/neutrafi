import { Slider } from '@/components/ui/slider'
import { formatDb, formatHz } from '@/lib/eq'
import { GRAPHIC_FREQUENCIES, type GraphicEq as GraphicEqState } from '@/types'

interface GraphicEqProps {
  settings: GraphicEqState
  enabled: boolean
  onChange: (index: number, gainDb: number) => void
}

export function GraphicEq({ settings, enabled, onChange }: GraphicEqProps) {
  return (
    <section>
      <div className="flex items-baseline justify-between gap-3">
        <h3 className="text-[13px] font-semibold">Graphic EQ</h3>
        <span className="nf-meta">10 bands · ±12 dB</span>
      </div>

      <div className="mt-4 grid grid-cols-[26px_minmax(0,1fr)] gap-3 max-[720px]:grid-cols-1">
        <div
          className="mt-7 flex h-[168px] flex-col items-end justify-between text-[11px] tabular-nums text-[var(--nf-color-text-tertiary)] max-[720px]:hidden"
          aria-hidden="true"
        >
          <span>+12</span>
          <span>0</span>
          <span>−12</span>
        </div>

        <div className="overflow-x-auto">
          <div className="grid min-w-[400px] grid-cols-10 gap-0 pt-2 max-[720px]:min-w-0 max-[720px]:grid-cols-5 max-[720px]:gap-y-6">
            {GRAPHIC_FREQUENCIES.map((frequency, index) => {
              const value = settings.bandsDb[index] ?? 0
              return (
                <div className="flex min-w-0 flex-col items-center gap-2" key={frequency}>
                  <div
                    className="text-[12px] font-semibold tabular-nums text-foreground"
                    data-testid={`graphic-value-${index}`}
                  >
                    {formatDb(value)}
                  </div>
                  <div className="flex h-[168px] w-7 items-center justify-center">
                    <Slider
                      orientation="vertical"
                      min={-12}
                      max={12}
                      step={0.1}
                      value={[value]}
                      disabled={!enabled}
                      onValueChange={([next]) => onChange(index, next)}
                      thumbLabel={`${formatHz(frequency)} Hz gain`}
                      className="h-[168px] w-6"
                    />
                  </div>
                  <div className="text-[11px] tabular-nums text-[var(--nf-color-text-tertiary)]">
                    {formatHz(frequency)}
                  </div>
                </div>
              )
            })}
          </div>
        </div>
      </div>
    </section>
  )
}
