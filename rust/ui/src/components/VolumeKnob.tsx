import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { cn } from '@/lib/utils'

export type VolumeKnobSize = 'sm' | 'md' | 'lg'

export interface VolumeKnobProps {
  value: number
  onChange: (value: number) => void
  size?: VolumeKnobSize
  label?: string
  ariaLabel?: string
  unit?: string
  disabled?: boolean
  hint?: string
  className?: string
  /** Overrides the dial's width class (e.g. a slightly smaller hero knob). */
  dialClassName?: string
  id?: string
}

const VIEW = 240
const CENTER = VIEW / 2
const RING_RADIUS = 100
const FACE_RADIUS = 84
const START_ANGLE = -135
const SWEEP = 270

const SIZE_CLASS: Record<VolumeKnobSize, string> = {
  sm: 'w-[112px]',
  md: 'w-[144px]',
  lg: 'w-[240px]',
}

const READOUT_CLASS: Record<VolumeKnobSize, string> = {
  sm: 'h-7 w-[100px] text-[15px]',
  md: 'h-8 w-[116px] text-[18px]',
  lg: 'h-11 w-[176px] text-[26px]',
}

function clamp(value: number, low = 0, high = 100): number {
  return Math.min(high, Math.max(low, value))
}

function point(radius: number, angle: number): { x: number; y: number } {
  const radians = (angle * Math.PI) / 180
  return { x: CENTER + radius * Math.sin(radians), y: CENTER - radius * Math.cos(radians) }
}

function arcPath(radius: number, fromAngle: number, toAngle: number): string {
  const start = point(radius, fromAngle)
  const end = point(radius, toAngle)
  const large = Math.abs(toAngle - fromAngle) > 180 ? 1 : 0
  return `M ${start.x.toFixed(2)} ${start.y.toFixed(2)} A ${radius} ${radius} 0 ${large} 1 ${end.x.toFixed(2)} ${end.y.toFixed(2)}`
}

function formatValue(value: number): string {
  return String(Math.round(clamp(value)))
}

export function VolumeKnob({
  value,
  onChange,
  size = 'lg',
  label = 'MASTER VOLUME',
  ariaLabel = 'Master volume',
  unit = '%',
  disabled = false,
  hint = '↑↓ adjust · PageUp/Down ±5 · type to set',
  className,
  dialClassName,
  id,
}: VolumeKnobProps) {
  const generatedId = useId()
  const sliderId = id ?? `volume-knob-${generatedId}`
  const [focused, setFocused] = useState(false)
  const [draft, setDraft] = useState<string | null>(null)
  const [dragging, setDragging] = useState(false)
  const dragRef = useRef<{ startY: number; startValue: number } | null>(null)
  const typeBuffer = useRef('')
  const typeTimer = useRef<number | null>(null)

  const safeValue = clamp(Number.isFinite(value) ? value : 0)
  const angle = START_ANGLE + (safeValue / 100) * SWEEP

  const commit = useCallback(
    (next: number) => {
      if (disabled) return
      onChange(clamp(next))
    },
    [disabled, onChange],
  )

  const nudge = useCallback(
    (delta: number) => {
      commit(safeValue + delta)
    },
    [commit, safeValue],
  )

  const startDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    if (disabled || event.button !== 0) return
    event.currentTarget.focus()
    event.currentTarget.setPointerCapture(event.pointerId)
    dragRef.current = { startY: event.clientY, startValue: safeValue }
    setDragging(true)
  }

  const moveDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    if (!drag || disabled) return
    const delta = (drag.startY - event.clientY) / 2
    commit(drag.startValue + delta)
  }

  const endDrag = () => {
    dragRef.current = null
    setDragging(false)
  }

  useEffect(
    () => () => {
      if (typeTimer.current !== null) window.clearTimeout(typeTimer.current)
    },
    [],
  )

  const handleSliderKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (disabled) return
    const step = event.shiftKey ? 10 : 1
    switch (event.key) {
      case 'ArrowUp':
      case 'ArrowRight':
        event.preventDefault()
        nudge(step)
        return
      case 'ArrowDown':
      case 'ArrowLeft':
        event.preventDefault()
        nudge(-step)
        return
      case 'PageUp':
        event.preventDefault()
        nudge(5)
        return
      case 'PageDown':
        event.preventDefault()
        nudge(-5)
        return
      case 'Home':
        event.preventDefault()
        commit(0)
        return
      case 'End':
        event.preventDefault()
        commit(100)
        return
      default:
        break
    }
    if (/^[0-9]$/.test(event.key)) {
      event.preventDefault()
      typeBuffer.current += event.key
      if (typeBuffer.current.length > 3) typeBuffer.current = typeBuffer.current.slice(-3)
      const typed = Number(typeBuffer.current)
      commit(typed)
      if (typeTimer.current !== null) window.clearTimeout(typeTimer.current)
      typeTimer.current = window.setTimeout(() => {
        typeBuffer.current = ''
      }, 900)
      return
    }
    if (event.key === 'Backspace') {
      event.preventDefault()
      typeBuffer.current = typeBuffer.current.slice(0, -1)
      if (typeBuffer.current) commit(Number(typeBuffer.current))
    }
  }

  const readoutValue = draft ?? formatValue(safeValue)

  const applyDraft = (next: string) => {
    setDraft(next)
    if (next.trim() === '') return
    const parsed = Number(next)
    if (Number.isFinite(parsed)) commit(parsed)
  }

  const finishDraft = () => {
    if (draft !== null && draft.trim() !== '') {
      const parsed = Number(draft)
      if (Number.isFinite(parsed)) commit(parsed)
      else commit(safeValue)
    }
    setDraft(null)
  }

  return (
    <div
      className={cn('flex flex-col items-center', className)}
      data-size={size}
      data-disabled={disabled || undefined}
    >
      <div
        id={sliderId}
        role="slider"
        tabIndex={disabled ? -1 : 0}
        aria-label={ariaLabel}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(safeValue)}
        aria-valuetext={`${Math.round(safeValue)} percent`}
        aria-disabled={disabled || undefined}
        data-testid="volume-knob"
        className={cn(
          'relative touch-none select-none rounded-full outline-none',
          SIZE_CLASS[size],
          dialClassName,
          disabled ? 'cursor-not-allowed opacity-45' : 'cursor-grab active:cursor-grabbing',
        )}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        onKeyDown={handleSliderKeyDown}
        onPointerDown={startDrag}
        onPointerMove={moveDrag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onWheel={(event) => {
          if (disabled) return
          event.preventDefault()
          nudge(event.deltaY < 0 ? 1 : -1)
        }}
      >
        <svg
          viewBox={`0 0 ${VIEW} ${VIEW}`}
          role="presentation"
          aria-hidden="true"
          className="block h-auto w-full overflow-visible"
        >
          {Array.from({ length: 41 }, (_, index) => {
            const tickAngle = START_ANGLE + (index / 40) * SWEEP
            const major = index % 10 === 0
            const mid = index % 5 === 0
            const start = point(RING_RADIUS + 8, tickAngle)
            const end = point(RING_RADIUS + 8 + (major ? 12 : mid ? 8 : 5), tickAngle)
            return (
              <line
                key={tickAngle}
                x1={start.x}
                y1={start.y}
                x2={end.x}
                y2={end.y}
                stroke={major ? 'var(--nf-color-text-secondary)' : 'var(--nf-color-border-strong)'}
                strokeWidth={major ? 1.5 : 1}
                strokeLinecap="round"
                opacity={major ? 1 : 0.8}
              />
            )
          })}

          <path
            d={arcPath(RING_RADIUS, START_ANGLE, START_ANGLE + SWEEP)}
            fill="none"
            stroke="var(--nf-color-border-strong)"
            strokeWidth={4}
            strokeLinecap="round"
          />
          {safeValue > 0.1 && (
            <path
              d={arcPath(RING_RADIUS, START_ANGLE, angle)}
              fill="none"
              stroke={disabled ? 'var(--nf-color-text-tertiary)' : 'var(--accent)'}
              strokeWidth={4.5}
              strokeLinecap="round"
            />
          )}
          {safeValue > 0.1 && (
            <circle
              cx={point(RING_RADIUS, angle).x}
              cy={point(RING_RADIUS, angle).y}
              r={3.5}
              fill={disabled ? 'var(--nf-color-text-tertiary)' : 'var(--accent)'}
            />
          )}

          <circle
            cx={CENTER}
            cy={CENTER}
            r={FACE_RADIUS + 2}
            fill="none"
            stroke="var(--nf-color-border-strong)"
            strokeWidth={1.5}
          />
          <circle
            cx={CENTER}
            cy={CENTER}
            r={FACE_RADIUS}
            fill="var(--nf-color-surface-raised)"
            stroke="var(--nf-color-border-default)"
            strokeWidth={1}
          />
          <circle
            cx={CENTER}
            cy={CENTER}
            r={FACE_RADIUS - 7}
            fill="none"
            stroke="var(--nf-color-border-subtle)"
            strokeWidth={1}
          />

          <g transform={`rotate(${angle} ${CENTER} ${CENTER})`}>
            <line
              x1={CENTER}
              y1={CENTER - RING_RADIUS * 0.24}
              x2={CENTER}
              y2={CENTER - RING_RADIUS * 0.8}
              stroke={disabled ? 'var(--nf-color-text-tertiary)' : 'var(--nf-color-text-primary)'}
              strokeWidth={dragging ? 4 : 3.5}
              strokeLinecap="round"
            />
            <circle
              cx={CENTER}
              cy={CENTER - RING_RADIUS * 0.7}
              r={2.5}
              fill={disabled ? 'var(--nf-color-text-tertiary)' : 'var(--accent)'}
            />
          </g>

          <circle
            cx={CENTER}
            cy={CENTER}
            r={FACE_RADIUS * 0.2}
            fill="var(--nf-color-surface-raised)"
            stroke="var(--nf-color-border-strong)"
            strokeWidth={1}
          />
          <circle cx={CENTER} cy={CENTER} r={1.5} fill="var(--nf-color-border-strong)" />

          {focused && (
            <circle
              cx={CENTER}
              cy={CENTER}
              r={RING_RADIUS + 18}
              fill="none"
              stroke="var(--accent-focus)"
              strokeWidth={3}
            />
          )}
        </svg>
      </div>

      {label && <span className="nf-eyebrow mt-2 text-center">{label}</span>}

      <div
        className={cn(
          'mt-1 flex items-center justify-center gap-1 rounded-field border bg-[var(--nf-color-surface-sunken)] px-2',
          READOUT_CLASS[size],
          focused
            ? 'border-2 border-[var(--accent-focus)]'
            : 'border-[var(--nf-color-border-strong)]',
        )}
      >
        <input
          type="text"
          inputMode="numeric"
          pattern="[0-9]*"
          aria-label={`${ariaLabel} value`}
          value={readoutValue}
          disabled={disabled}
          onFocus={(event) => {
            event.currentTarget.select()
            setDraft(formatValue(safeValue))
          }}
          onChange={(event) => applyDraft(event.target.value.replace(/[^0-9]/g, ''))}
          onBlur={finishDraft}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault()
              finishDraft()
              event.currentTarget.blur()
            } else if (event.key === 'Escape') {
              event.preventDefault()
              setDraft(null)
              event.currentTarget.blur()
            } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
              event.preventDefault()
              nudge(event.key === 'ArrowUp' ? 1 : -1)
              setDraft(null)
            }
          }}
          className={cn(
            'min-w-0 flex-1 border-0 bg-transparent p-0 text-right font-mono tabular-nums text-foreground outline-none',
            'text-[length:inherit] leading-none',
          )}
          style={{ fontSize: 'inherit' }}
        />
        {unit && (
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">{unit}</span>
        )}
      </div>

      {hint && (
        <p className="mt-1.5 max-w-[220px] text-center font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {hint}
        </p>
      )}
    </div>
  )
}
