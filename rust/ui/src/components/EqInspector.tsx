import { Trash2 } from 'lucide-react'
import { useId, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { isStepEvent, parseNumberDraft } from '@/components/ui/number-input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { clampField, fieldRange, KIND_NAMES, kindUsesGain, type Field } from '@/lib/eqGraph'
import { CHANNELS, type Channel, type FilterKind, type ParametricBand } from '@/types'

const CHANNEL_NAMES: Record<Channel, string> = {
  both: 'Both channels',
  left: 'Left',
  right: 'Right',
}

interface EqInspectorProps {
  band: ParametricBand | null
  index: number
  count: number
  maxBands: number
  onChange: (index: number, patch: Partial<ParametricBand>) => void
  onRemove: (index: number) => void
}

export function EqInspector({
  band,
  index,
  count,
  maxBands,
  onChange,
  onRemove,
}: EqInspectorProps) {
  return (
    <section
      className="nf-well px-4 pb-2 pt-3"
      aria-labelledby="eq-inspector-title"
      data-testid="eq-inspector"
    >
      <div className="flex items-baseline justify-between gap-3">
        <h3 id="eq-inspector-title" className="text-[13px] font-semibold">
          {band ? `Band ${index + 1}` : 'Band'}
        </h3>
        <span className="nf-meta">
          {count} / {maxBands} bands
        </span>
      </div>

      {band ? (
        <div className="mt-2 flex flex-wrap items-start gap-x-3 gap-y-1">
          <div className="grid min-w-[272px] flex-[2_1_0px] grid-cols-2 gap-3">
            <label className="flex flex-col gap-1 text-[11px] text-muted-foreground">
              Type
              <Select
                value={band.kind}
                onValueChange={(value) => onChange(index, { kind: value as FilterKind })}
              >
                <SelectTrigger aria-label="Type" className="h-8 text-[12px]">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {(Object.keys(KIND_NAMES) as FilterKind[]).map((kind) => (
                    <SelectItem key={kind} value={kind}>
                      {KIND_NAMES[kind]}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
            <label className="flex flex-col gap-1 text-[11px] text-muted-foreground">
              Channels
              <Select
                value={band.channel}
                onValueChange={(value) => onChange(index, { channel: value as Channel })}
              >
                <SelectTrigger aria-label="Channels" className="h-8 text-[12px]">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {CHANNELS.map((item) => (
                    <SelectItem key={item.value} value={item.value}>
                      {CHANNEL_NAMES[item.value]}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
          </div>

          <div className="grid min-w-[240px] flex-[3_1_0px] grid-cols-3 gap-3">
            <NumberField
              key={`${index}-f`}
              label="Frequency"
              unit="Hz"
              field="frequencyHz"
              value={band.frequencyHz}
              step={1}
              decimals={band.frequencyHz >= 100 ? 0 : 1}
              onCommit={(frequencyHz) => onChange(index, { frequencyHz })}
            />
            <NumberField
              key={`${index}-g`}
              label="Gain"
              unit="dB"
              field="gainDb"
              value={band.gainDb}
              step={0.1}
              decimals={1}
              disabled={!kindUsesGain(band.kind)}
              onCommit={(gainDb) => onChange(index, { gainDb })}
            />
            <NumberField
              key={`${index}-q`}
              label="Q"
              unit=""
              field="q"
              value={band.q}
              step={0.01}
              decimals={2}
              onCommit={(q) => onChange(index, { q })}
            />
          </div>
          <div className="mb-[18px] flex h-8 shrink-0 items-center gap-3 self-end">
            <label className="flex items-center gap-2 whitespace-nowrap text-[12px]">
              <Checkbox
                checked={band.enabled}
                aria-label="Band enabled"
                onCheckedChange={(checked) => onChange(index, { enabled: checked === true })}
              />
              Enabled
            </label>
            <Button
              variant="ghost"
              size="sm"
              className="text-muted-foreground hover:text-[var(--nf-color-feedback-danger)]"
              onClick={() => onRemove(index)}
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              Remove band
            </Button>
          </div>
          {!kindUsesGain(band.kind) && (
            <p className="nf-meta w-full pb-1">
              This filter type has no gain; it only shapes frequency and Q.
            </p>
          )}
        </div>
      ) : (
        <p className="mb-1.5 mt-1 text-[12px] text-muted-foreground">
          {count === 0
            ? 'No bands yet. Double-click the graph or press + to start shaping the sound.'
            : 'Select a node on the graph to edit it.'}
        </p>
      )}
    </section>
  )
}

interface NumberFieldProps {
  label: string
  unit: string
  field: Field
  value: number
  step: number
  decimals: number
  disabled?: boolean
  onCommit: (value: number) => void
}

/** Typed text applies on Enter or blur, a step at once. Out-of-range values are clamped and the limit is shown. */
function NumberField({
  label,
  unit,
  field,
  value,
  step,
  decimals,
  disabled,
  onCommit,
}: NumberFieldProps) {
  const id = useId()
  const [low, high] = fieldRange(field)
  const shown = Number(value.toFixed(decimals)).toString()
  const [draft, setDraft] = useState<string | null>(null)
  const [clampNote, setClampNote] = useState<string | null>(null)

  const check = (text: string) => {
    const result = clampField(field, parseNumberDraft(text) ?? NaN)
    setClampNote(
      result.valid && result.clamped ? `Limit ${low} to ${high}${unit ? ` ${unit}` : ''}` : null,
    )
    return result
  }
  const commit = (text: string | null) => {
    if (text === null) return
    setDraft(null)
    const result = check(text)
    if (result.valid) onCommit(result.value)
  }

  return (
    <div className="flex min-w-0 flex-col gap-1">
      <label htmlFor={id} className="text-[11px] text-muted-foreground">
        {label}
        {unit ? ` (${unit})` : ''}
      </label>
      <Input
        id={id}
        type="number"
        inputMode="decimal"
        min={low}
        max={high}
        step={step}
        disabled={disabled}
        value={draft ?? shown}
        onChange={(event) => {
          if (isStepEvent(event)) commit(event.target.value)
          else {
            setDraft(event.target.value)
            check(event.target.value)
          }
        }}
        onBlur={() => commit(draft)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commit(draft)
        }}
        className="h-8 px-2.5 text-[12.5px] tabular-nums"
      />
      <p
        role="status"
        className="min-h-[14px] text-[10.5px] text-[var(--nf-color-feedback-warning)]"
      >
        {clampNote ?? ''}
      </p>
    </div>
  )
}
