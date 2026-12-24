import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { cn } from '@/lib/utils'
import { wheelSteps } from '@/lib/wheel'

type VolumeKnobSize = 'sm' | 'md' | 'lg'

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
// Liquid Glass knob (28-liquid-glass.mjs drawKnob): lit arc, recessed well, raised disc.
const OUTER = 112
const RING_RADIUS = OUTER * 0.94
const RING_WIDTH = OUTER * 0.12
const WELL_RADIUS = OUTER * 0.8
const DISC_RADIUS = OUTER * 0.7
const START_ANGLE = -135
const SWEEP = 270

const SIZE_CLASS: Record<VolumeKnobSize, string> = {
  sm: 'w-[112px]',
  md: 'w-[144px]',
  lg: 'w-[240px]',
}

const READOUT_CLASS: Record<VolumeKnobSize, string> = {
  sm: 'h-8 w-[100px] text-[22px]',
  md: 'h-10 w-[116px] text-[30px]',
  // 28-liquid-glass drawMasterCard: 60 px light numerals, 22 px unit.
  lg: 'h-[68px] w-[184px] text-[60px]',
}

const UNIT_CLASS: Record<VolumeKnobSize, string> = {
  sm: 'text-[11px]',
  md: 'text-[14px]',
  lg: 'text-[22px]',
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
  const gradientId = `knob-${generatedId.replace(/[^a-zA-Z0-9_-]/g, '')}`
  const [focused, setFocused] = useState(false)
  /** The number being typed in the field. It is sent on Enter or blur, not on each key. */
  const [draft, setDraft] = useState<string | null>(null)
  const discard = useRef(false)
  const [dragging, setDragging] = useState(false)
  const dragRef = useRef<{ startY: number; startValue: number } | null>(null)
  const typeBuffer = useRef('')
  const typeTimer = useRef<number | null>(null)

  const safeValue = clamp(Number.isFinite(value) ? value : 0)
  const angle = START_ANGLE + (safeValue / 100) * SWEEP

  // The last value sent, so several wheel or key events inside one frame add
  // up instead of each starting from the not-yet-rendered value.
  const latest = useRef(safeValue)
  useLayoutEffect(() => {
    latest.current = safeValue
  }, [safeValue])

  const commit = useCallback(
    (next: number) => {
      if (disabled) return
      typeBuffer.current = ''
      latest.current = clamp(next)
      onChange(latest.current)
    },
    [disabled, onChange],
  )

  const nudge = useCallback(
    (delta: number) => {
      commit(latest.current + delta)
    },
    [commit],
  )

  const startDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    if (disabled || event.button !== 0) return
    event.currentTarget.focus()
    // The ring is for the keyboard; a browser may count this focus() as one.
    setFocused(false)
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

  // Wheel and trackpad: React's onWheel is passive, so the page would scroll
  // along; a native listener can stop it.
  const dialRef = useRef<HTMLDivElement>(null)
  const wheelRef = useRef({ nudge, disabled, rest: 0 })
  useLayoutEffect(() => {
    wheelRef.current.nudge = nudge
    wheelRef.current.disabled = disabled
  })
  useEffect(() => {
    const dial = dialRef.current
    if (!dial) return
    const onWheel = (event: WheelEvent) => {
      const wheel = wheelRef.current
      if (wheel.disabled) return
      event.preventDefault()
      const steps = wheelSteps(event as WheelEvent & { wheelDeltaY?: number }, wheel)
      if (steps !== 0) wheel.nudge(steps)
    }
    dial.addEventListener('wheel', onWheel, { passive: false })
    return () => dial.removeEventListener('wheel', onWheel)
  }, [])

  useEffect(
    () => () => {
      if (typeTimer.current !== null) window.clearTimeout(typeTimer.current)
    },
    [],
  )

  const handleSliderKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (disabled) return
    setFocused(true)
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
    // Ctrl or Cmd with a digit switches tabs.
    if (/^[0-9]$/.test(event.key) && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault()
      if (event.repeat) return
      const longer = typeBuffer.current + event.key
      // Clamping would jump to full volume: the digit starts a new number instead.
      const typed = Number(longer) > 100 ? event.key : longer
      commit(Number(typed))
      typeBuffer.current = typed
      if (typeTimer.current !== null) window.clearTimeout(typeTimer.current)
      typeTimer.current = window.setTimeout(() => {
        typeBuffer.current = ''
      }, 900)
      return
    }
    if (event.key === 'Backspace') {
      event.preventDefault()
      const typed = typeBuffer.current.slice(0, -1)
      if (typed) commit(Number(typed))
      typeBuffer.current = typed
    }
  }

  const readoutValue = draft ?? formatValue(safeValue)

  const finishDraft = () => {
    if (draft && !discard.current) commit(Number(draft))
    discard.current = false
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
        onFocus={(event) => setFocused(event.currentTarget.matches(':focus-visible'))}
        onBlur={() => setFocused(false)}
        onKeyDown={handleSliderKeyDown}
        onPointerDown={startDrag}
        onPointerMove={moveDrag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        ref={dialRef}
      >
        <svg
          viewBox={`0 0 ${VIEW} ${VIEW}`}
          role="presentation"
          aria-hidden="true"
          className="block h-auto w-full overflow-visible"
        >
          <defs>
            <linearGradient id={`${gradientId}-arc`} x1="0" y1="1" x2="1" y2="0">
              <stop offset="0" stopColor="var(--accent-2)" />
              <stop offset="1" stopColor="var(--accent)" />
            </linearGradient>
            <linearGradient id={`${gradientId}-well`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="var(--nf-knob-well-top)" />
              <stop offset="1" stopColor="var(--nf-knob-well-bottom)" />
            </linearGradient>
            <linearGradient id={`${gradientId}-disc`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="var(--nf-knob-disc-top)" />
              <stop offset="1" stopColor="var(--nf-knob-disc-bottom)" />
            </linearGradient>
            <linearGradient id={`${gradientId}-spec`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="#FFFFFF" stopOpacity="var(--nf-knob-spec)" />
              <stop offset="1" stopColor="#FFFFFF" stopOpacity="0" />
            </linearGradient>
          </defs>

          <path
            d={arcPath(RING_RADIUS, START_ANGLE, START_ANGLE + SWEEP)}
            fill="none"
            stroke="var(--nf-glass-track)"
            strokeWidth={RING_WIDTH}
            strokeLinecap="round"
          />
          {safeValue > 0.1 && (
            <path
              d={arcPath(RING_RADIUS, START_ANGLE, angle)}
              fill="none"
              stroke={disabled ? 'var(--nf-color-text-tertiary)' : `url(#${gradientId}-arc)`}
              strokeWidth={RING_WIDTH}
              strokeLinecap="round"
              style={disabled ? undefined : { filter: 'drop-shadow(0 0 6px var(--nf-glow))' }}
            />
          )}

          <circle cx={CENTER} cy={CENTER} r={WELL_RADIUS} fill={`url(#${gradientId}-well)`} />
          <circle
            cx={CENTER}
            cy={CENTER}
            r={DISC_RADIUS}
            fill={`url(#${gradientId}-disc)`}
            stroke="var(--nf-glass-rim)"
            strokeWidth={1}
            style={{ filter: 'drop-shadow(0 8px 14px rgba(0, 0, 0, 0.35))' }}
          />
          <ellipse
            cx={CENTER}
            cy={CENTER - DISC_RADIUS * 0.54}
            rx={DISC_RADIUS * 0.62}
            ry={DISC_RADIUS * 0.36}
            fill={`url(#${gradientId}-spec)`}
          />
          <circle
            cx={point(DISC_RADIUS * 0.72, angle).x}
            cy={point(DISC_RADIUS * 0.72, angle).y}
            r={dragging ? 6.5 : 5.5}
            fill={disabled ? 'var(--nf-color-text-tertiary)' : 'var(--accent)'}
            style={disabled ? undefined : { filter: 'drop-shadow(0 0 5px var(--nf-glow))' }}
          />

          {focused && (
            <circle
              cx={CENTER}
              cy={CENTER}
              r={OUTER + 6}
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
          'mt-1 flex items-baseline justify-center gap-1 rounded-field border px-2 font-light tracking-[-0.03em]',
          READOUT_CLASS[size],
          focused
            ? 'border-2 border-[var(--accent-focus)]'
            : 'border-transparent hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
        )}
      >
        <input
          type="text"
          inputMode="numeric"
          pattern="[0-9]*"
          aria-label={`${ariaLabel} value`}
          value={readoutValue}
          disabled={disabled}
          onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => {
            const typed = event.target.value.replace(/[.,].*|[^0-9]/g, '')
            // A digit too many is not taken: 255 stays 25 and does not become 100.
            if (Number(typed) <= 100) setDraft(typed)
          }}
          onBlur={finishDraft}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault()
              event.currentTarget.blur()
            } else if (event.key === 'Escape') {
              event.preventDefault()
              discard.current = true
              event.currentTarget.blur()
            } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
              event.preventDefault()
              const step = event.key === 'ArrowUp' ? 1 : -1
              if (draft) commit(Number(draft) + step)
              else nudge(step)
              setDraft(null)
            }
          }}
          className={cn(
            'min-w-0 flex-1 border-0 bg-transparent p-0 text-right tabular-nums text-foreground outline-none',
            'text-[length:inherit] leading-none',
          )}
          style={{ fontSize: 'inherit' }}
        />
        {unit && (
          <span
            className={cn('font-normal text-[var(--nf-color-text-secondary)]', UNIT_CLASS[size])}
          >
            {unit}
          </span>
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
