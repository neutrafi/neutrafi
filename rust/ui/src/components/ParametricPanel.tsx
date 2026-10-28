import { Plus, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { formatDb } from '@/lib/eq'
import { CHANNELS, FILTER_TYPES, type Channel, type FilterKind, type ParametricBand } from '@/types'

interface ParametricPanelProps {
  bands: ParametricBand[]
  onChange: (index: number, patch: Partial<ParametricBand>) => void
  onAdd: () => void
  onRemove: (index: number) => void
}

export function ParametricPanel({ bands, onChange, onAdd, onRemove }: ParametricPanelProps) {
  return (
    <section className="flex flex-col p-6">
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[13px] font-medium tracking-[-0.01em]">Parametric</h2>
        <span className="font-mono text-[9.5px] text-muted-foreground">{bands.length} / 16</span>
      </div>

      {bands.length === 0 ? (
        <p className="mt-4 px-1 text-[11px] text-muted-foreground">
          No bands yet. Add one or import an APO config.
        </p>
      ) : (
        <>
          <div className="mt-4 grid grid-cols-[14px_52px_1fr_1fr_1fr_1fr_18px] gap-1 px-1 pb-1 text-[9px] text-muted-foreground">
            <span />
            <span>Type</span>
            <span>Freq</span>
            <span>Gain</span>
            <span>Q</span>
            <span>Ch</span>
            <span />
          </div>

          <div className="max-h-[220px] overflow-auto">
            {bands.map((band, index) => {
              const usesGain =
                FILTER_TYPES.find((item) => item.value === band.kind)?.usesGain ?? false
              return (
                <div
                  className={`grid grid-cols-[14px_52px_1fr_1fr_1fr_1fr_18px] items-center gap-1 border-t border-border/70 px-1 py-1.5 ${band.enabled ? '' : 'opacity-45'}`}
                  key={`${index}-${band.kind}`}
                >
                  <Checkbox
                    checked={band.enabled}
                    aria-label={`Enable band ${index + 1}`}
                    onCheckedChange={(checked) => onChange(index, { enabled: checked === true })}
                  />
                  <Select
                    value={band.kind}
                    onValueChange={(value) => onChange(index, { kind: value as FilterKind })}
                  >
                    <SelectTrigger
                      aria-label={`Band ${index + 1} type`}
                      className="h-7 px-1.5 font-mono text-[10px]"
                    >
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {FILTER_TYPES.map((item) => (
                        <SelectItem key={item.value} value={item.value}>
                          {item.label}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                  <Input
                    type="number"
                    min={1}
                    max={24000}
                    step={1}
                    value={Math.round(band.frequencyHz)}
                    aria-label={`Band ${index + 1} frequency`}
                    onChange={(event) =>
                      onChange(index, { frequencyHz: Number(event.target.value) })
                    }
                    className="h-7 px-1.5 font-mono text-[10px]"
                  />
                  <Input
                    type="number"
                    min={-24}
                    max={24}
                    step={0.1}
                    value={formatDb(band.gainDb)}
                    disabled={!usesGain}
                    aria-label={`Band ${index + 1} gain`}
                    onChange={(event) => onChange(index, { gainDb: Number(event.target.value) })}
                    className="h-7 px-1.5 font-mono text-[10px]"
                  />
                  <Input
                    type="number"
                    min={0.1}
                    max={18}
                    step={0.01}
                    value={Number(band.q.toFixed(2))}
                    aria-label={`Band ${index + 1} Q`}
                    onChange={(event) => onChange(index, { q: Number(event.target.value) })}
                    className="h-7 px-1.5 font-mono text-[10px]"
                  />
                  <Select
                    value={band.channel}
                    onValueChange={(value) => onChange(index, { channel: value as Channel })}
                  >
                    <SelectTrigger
                      aria-label={`Band ${index + 1} channel`}
                      className="h-7 px-1 font-mono text-[10px]"
                    >
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {CHANNELS.map((item) => (
                        <SelectItem key={item.value} value={item.value}>
                          {item.label}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6 text-muted-foreground hover:text-destructive"
                    aria-label={`Remove band ${index + 1}`}
                    onClick={() => onRemove(index)}
                  >
                    <X className="h-3 w-3" />
                  </Button>
                </div>
              )
            })}
          </div>
        </>
      )}

      <Button
        variant="outline"
        size="sm"
        className="mt-2 w-full"
        onClick={onAdd}
        disabled={bands.length >= 16}
      >
        <Plus className="h-3 w-3" />
        Add band
      </Button>
    </section>
  )
}
