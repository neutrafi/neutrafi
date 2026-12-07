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
    suggestedDb < -0.05
      ? `Suggested ${formatDb(suggestedDb).replace('-', '−')} dB`
      : 'No headroom correction needed.'

  return (
    <section
      className="flex flex-wrap items-center gap-x-3 gap-y-2"
      aria-labelledby="eq-preamp-title"
    >
      <h3 id="eq-preamp-title" className="w-[60px] text-[13px] font-semibold">
        Preamp
      </h3>
      <Slider
        min={-24}
        max={24}
        step={0.1}
        value={[preampDb]}
        onValueChange={([value]) => onChange(value)}
        thumbLabel="Preamp"
        className="min-w-[140px] max-w-[320px] flex-1"
      />
      <div className="flex items-center gap-1.5">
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
          className="h-8 w-[68px] px-2 text-center text-[13px] font-semibold tabular-nums"
        />
        <span className="text-[12px] text-[var(--nf-color-text-secondary)]">dB</span>
      </div>
      <Button variant="secondary" size="sm" onClick={onAuto}>
        Auto
      </Button>
      <p className="ml-auto text-[12px] text-[var(--nf-color-text-secondary)]">{suggestion}</p>
    </section>
  )
}
