import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import { formatDb } from '@/lib/eq'

interface PreampPanelProps {
  preampDb: number
  suggestedDb: number
  onChange: (value: number) => void
  onAuto: () => void
}

export function PreampPanel({ preampDb, suggestedDb, onChange, onAuto }: PreampPanelProps) {
  const suggestion =
    suggestedDb < -0.05 ? `Suggested ${formatDb(suggestedDb)} dB` : 'No headroom correction needed.'

  return (
    <section className="p-6">
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[13px] font-medium tracking-[-0.01em]">Preamp</h2>
      </div>

      <div className="mt-4 flex items-center gap-3">
        <Slider
          min={-24}
          max={24}
          step={0.1}
          value={[preampDb]}
          onValueChange={([value]) => onChange(value)}
          thumbLabel="Preamp"
          className="flex-1"
        />
        <Input
          type="number"
          min={-24}
          max={24}
          step={0.1}
          value={formatDb(preampDb)}
          aria-label="Preamp dB"
          onChange={(event) => {
            const value = Number(event.target.value)
            if (Number.isFinite(value)) onChange(value)
          }}
          className="w-[76px] text-center font-mono text-base text-primary"
        />
        <Button variant="outline" size="sm" onClick={onAuto}>
          Auto
        </Button>
      </div>

      <p className="mt-3 text-[11px] text-muted-foreground">{suggestion}</p>
    </section>
  )
}
