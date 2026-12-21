import * as React from 'react'
import { Input } from '@/components/ui/input'

/** Parse a typed number, or null for empty or nonsense text. */
export function parseNumberDraft(text: string): number | null {
  const trimmed = text.trim()
  if (trimmed === '') return null
  const value = Number(trimmed)
  return Number.isFinite(value) ? value : null
}

/** Clamp a typed number to the field's real range, or null for nonsense. */
export function clampNumberDraft(text: string, min: number, max: number): number | null {
  const value = parseNumberDraft(text)
  if (value === null) return null
  return Math.min(max, Math.max(min, value))
}

/** Arrow keys, the wheel and the spin buttons send a plain event; typing and pasting name an input type. */
export function isStepEvent(event: React.ChangeEvent<HTMLInputElement>): boolean {
  return !(event.nativeEvent as InputEvent).inputType
}

interface NumberInputProps extends Omit<
  React.ComponentProps<'input'>,
  'type' | 'min' | 'max' | 'step' | 'value' | 'onChange'
> {
  value: string | number
  min: number
  max: number
  step?: number
  /** Called with a finite number clamped to `min..max`: at once for a step, on Enter or blur for typed text. */
  onCommit: (value: number) => void
}

/**
 * Number field that keeps typed text until Enter or blur, clamps the value to
 * the real range and restores the last value for empty or nonsense text.
 */
export const NumberInput = React.forwardRef<HTMLInputElement, NumberInputProps>(
  ({ value, min, max, step, onCommit, onBlur, onKeyDown, ...props }, ref) => {
    const [draft, setDraft] = React.useState<string | null>(null)
    const commit = (text: string | null) => {
      if (text === null) return
      const next = clampNumberDraft(text, min, max)
      setDraft(null)
      if (next === null) return
      const current = typeof value === 'number' ? value : parseNumberDraft(value)
      if (next !== current) onCommit(next)
    }
    return (
      <Input
        ref={ref}
        type="number"
        min={min}
        max={max}
        step={step}
        value={draft ?? value}
        onChange={(event) => {
          if (isStepEvent(event)) commit(event.target.value)
          else setDraft(event.target.value)
        }}
        onBlur={(event) => {
          commit(draft)
          onBlur?.(event)
        }}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commit(draft)
          onKeyDown?.(event)
        }}
        {...props}
      />
    )
  },
)
NumberInput.displayName = 'NumberInput'
