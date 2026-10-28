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
    <section className="p-6">
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[13px] font-medium tracking-[-0.01em]">Graphic EQ</h2>
        <span className="font-mono text-[9.5px] text-muted-foreground">10 bands · ±12 dB</span>
      </div>

      <div className="mt-4 grid grid-cols-[26px_minmax(0,1fr)] gap-3 max-[720px]:grid-cols-1">
        <div
          className="mt-5 flex h-[168px] flex-col items-end justify-between font-mono text-[8.5px] text-muted-foreground max-[720px]:hidden"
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
                    className="font-mono text-[10.5px] tabular-nums text-primary"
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
                      thumbClassName="h-[18px] w-2.5 rounded-[3px] border-0 bg-primary"
                    />
                  </div>
                  <div className="font-mono text-[9px] text-muted-foreground">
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
