import { useEffect, useRef, type ReactNode } from 'react'
import { useAppearance } from '@/components/AppearanceProvider'
import { approximateResponse, formatHz } from '../lib/eq'
import { GRAPH } from '../lib/eqGraph'
import { GRAPHIC_FREQUENCIES, type GlobalEq, type ResponsePoint } from '../types'

export interface ResponseCurveProps {
  settings?: GlobalEq
  response?: ResponsePoint[]
  target?: ResponsePoint[]
  measured?: ResponsePoint[]
  headroomLabel?: string
  height?: number
  compact?: boolean
  bypassed?: boolean
  ariaLabel?: string
  showLegend?: boolean
  showNodes?: boolean
  title?: string
  /** Rendered over the canvas (interactive overlays). */
  children?: ReactNode
}

const DB_MIN = -18
const DB_MAX = 18

function cssVar(name: string, fallback: string): string {
  if (typeof window === 'undefined') return fallback
  const value = window.getComputedStyle(document.documentElement).getPropertyValue(name).trim()
  return value || fallback
}

function clamp(db: number): number {
  return Math.min(DB_MAX, Math.max(DB_MIN, Number.isFinite(db) ? db : 0))
}

function interpolate(points: ResponsePoint[], hz: number): number {
  if (points.length === 0) return 0
  if (hz <= points[0].hz) return points[0].db
  if (hz >= points[points.length - 1].hz) return points[points.length - 1].db
  for (let index = 1; index < points.length; index += 1) {
    const previous = points[index - 1]
    const current = points[index]
    if (hz <= current.hz) {
      const span = Math.log2(current.hz / previous.hz) || 1
      const t = Math.log2(hz / previous.hz) / span
      return previous.db + (current.db - previous.db) * t
    }
  }
  return points[points.length - 1].db
}

export function ResponseCurve({
  settings,
  response = [],
  target = [],
  measured = [],
  headroomLabel,
  height = 250,
  compact = false,
  bypassed = false,
  ariaLabel = 'Frequency response',
  showLegend = false,
  showNodes = true,
  title,
  children,
}: ResponseCurveProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const { mode, accent, contrast } = useAppearance()

  useEffect(() => {
    const canvas = canvasRef.current
    const parent = canvas?.parentElement
    if (!canvas || !parent) return

    const draw = () => {
      const width = parent.clientWidth
      const canvasHeight = parent.clientHeight
      if (width <= 0 || canvasHeight <= 0) return
      const dpr = window.devicePixelRatio || 1
      canvas.width = Math.round(width * dpr)
      canvas.height = Math.round(canvasHeight * dpr)
      canvas.style.width = `${width}px`
      canvas.style.height = `${canvasHeight}px`
      const ctx = canvas.getContext('2d')
      if (!ctx) return
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, width, canvasHeight)

      const chart = cssVar('--nf-color-chart-canvas', mode === 'dark' ? '#151817' : '#FFFFFF')
      const gridMinor = cssVar('--nf-color-chart-grid-minor', '#EDEEE9')
      const gridMajor = cssVar('--nf-color-chart-grid-major', '#DDDED7')
      const axisLine = cssVar('--nf-color-chart-axis-line', '#D2D3CC')
      const axisLabel = cssVar('--nf-color-chart-axis-label', '#6F736C')
      const measuredColour = cssVar('--nf-color-chart-series-measured', '#5A6270')
      const targetColour = cssVar('--nf-color-chart-series-target', '#161815')
      const correctedColour = cssVar('--nf-color-chart-series-corrected', '#1D4ED8')

      ctx.fillStyle = chart
      ctx.fillRect(0, 0, width, canvasHeight)

      const pad = compact ? { left: 30, right: 10, top: 12, bottom: 18 } : GRAPH.pad
      const plotWidth = width - pad.left - pad.right
      const plotHeight = canvasHeight - pad.top - pad.bottom
      const fMin = 20
      const fMax = 20000
      const x = (frequency: number) =>
        pad.left +
        ((Math.log10(frequency) - Math.log10(fMin)) / (Math.log10(fMax) - Math.log10(fMin))) *
          plotWidth
      const y = (db: number) => pad.top + ((DB_MAX - db) / (DB_MAX - DB_MIN)) * plotHeight

      ctx.font = compact
        ? '10px ui-monospace, Menlo, monospace'
        : '10px ui-monospace, Menlo, monospace'
      ctx.textAlign = 'right'
      ctx.textBaseline = 'middle'
      const dbTicks = compact ? [12, 0, -12] : [18, 12, 6, 0, -6, -12, -18]
      for (const db of dbTicks) {
        const yy = y(db)
        ctx.strokeStyle = db === 0 ? axisLine : db % 12 === 0 ? gridMajor : gridMinor
        ctx.lineWidth = db === 0 ? 1.5 : 1
        ctx.beginPath()
        ctx.moveTo(pad.left, yy)
        ctx.lineTo(width - pad.right, yy)
        ctx.stroke()
        if (!compact || db === 0) {
          ctx.fillStyle = db === 0 ? axisLabel : axisLabel
          ctx.fillText(`${db > 0 ? '+' : ''}${db}`, pad.left - 6, yy)
        }
      }

      ctx.textAlign = 'center'
      ctx.textBaseline = 'top'
      const frequencyTicks = compact
        ? [20, 100, 1000, 10000, 20000]
        : [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000]
      for (const frequency of frequencyTicks) {
        const xx = x(frequency)
        ctx.strokeStyle = gridMinor
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.moveTo(xx, pad.top)
        ctx.lineTo(xx, canvasHeight - pad.bottom)
        ctx.stroke()
        ctx.fillStyle = axisLabel
        ctx.fillText(formatHz(frequency), xx, canvasHeight - pad.bottom + 5)
      }

      ctx.strokeStyle = axisLine
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.moveTo(pad.left, canvasHeight - pad.bottom)
      ctx.lineTo(width - pad.right, canvasHeight - pad.bottom)
      ctx.stroke()

      const samples =
        response.length > 1
          ? response
          : settings
            ? Array.from({ length: 240 }, (_, index) => {
                const frequency = 20 * Math.pow(1000, index / 239)
                return { hz: frequency, db: approximateResponse(settings, frequency) }
              })
            : []

      const drawSeries = (
        points: ResponsePoint[],
        colour: string,
        lineWidth: number,
        dash: number[] = [],
      ) => {
        if (points.length === 0) return
        ctx.save()
        ctx.beginPath()
        points.forEach((point, index) => {
          const xx = x(point.hz)
          const yy = y(clamp(point.db))
          if (index === 0) ctx.moveTo(xx, yy)
          else ctx.lineTo(xx, yy)
        })
        ctx.strokeStyle = colour
        ctx.lineWidth = lineWidth
        ctx.setLineDash(dash)
        ctx.lineJoin = 'round'
        ctx.lineCap = 'round'
        ctx.stroke()
        ctx.restore()
      }

      drawSeries(measured, measuredColour, 1.5)
      drawSeries(target, targetColour, 1.5, [6, 4])
      drawSeries(samples, correctedColour, 2.5)

      if (showNodes && settings?.graphic.enabled && response.length > 1 && !compact) {
        for (const frequency of GRAPHIC_FREQUENCIES) {
          const db = interpolate(response, frequency)
          ctx.beginPath()
          ctx.arc(x(frequency), y(clamp(db)), 2.2, 0, Math.PI * 2)
          ctx.fillStyle = chart
          ctx.fill()
          ctx.strokeStyle = correctedColour
          ctx.lineWidth = 1.2
          ctx.stroke()
        }
      }

      if (bypassed) {
        ctx.fillStyle = mode === 'dark' ? 'rgba(18,20,19,0.72)' : 'rgba(247,247,245,0.74)'
        ctx.fillRect(0, 0, width, canvasHeight)
        ctx.fillStyle = cssVar('--nf-color-text-primary', '#1B1D1B')
        ctx.font = `600 ${compact ? 10 : 12}px ui-sans-serif, system-ui`
        ctx.textAlign = 'center'
        ctx.textBaseline = 'middle'
        ctx.fillText('Correction bypassed', width / 2, canvasHeight / 2)
      }

      if (settings && !settings.enabled) {
        ctx.fillStyle = mode === 'dark' ? 'rgba(18,20,19,0.62)' : 'rgba(247,247,245,0.7)'
        ctx.fillRect(0, 0, width, canvasHeight)
        ctx.fillStyle = cssVar('--nf-color-text-primary', '#1B1D1B')
        ctx.font = `600 ${compact ? 10 : 12}px ui-sans-serif, system-ui`
        ctx.textAlign = 'center'
        ctx.textBaseline = 'middle'
        ctx.fillText('Correction off', width / 2, canvasHeight / 2)
      }
    }

    draw()
    const observer = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(draw) : null
    observer?.observe(parent)
    window.addEventListener('resize', draw)
    return () => {
      observer?.disconnect()
      window.removeEventListener('resize', draw)
    }
  }, [response, settings, target, measured, compact, bypassed, mode, accent, contrast, showNodes])

  return (
    <figure className="m-0">
      {title && (
        <figcaption className="mb-2 flex items-baseline justify-between gap-2">
          <span className="text-[13px] font-medium">{title}</span>
          {headroomLabel && <span className="nf-meta">{headroomLabel}</span>}
        </figcaption>
      )}
      <div
        className="relative overflow-hidden rounded-field border border-[var(--nf-color-border-default)]"
        style={{ height }}
      >
        <canvas ref={canvasRef} aria-label={ariaLabel} className="block h-full w-full" role="img" />
        {showLegend && (
          <div className="pointer-events-none absolute right-2 top-2 flex flex-wrap justify-end gap-x-3 gap-y-1">
            {measured.length > 0 && (
              <LegendItem colour="var(--nf-color-chart-series-measured)" label="Measured" />
            )}
            {target.length > 0 && (
              <LegendItem colour="var(--nf-color-chart-series-target)" label="Target" dashed />
            )}
            <LegendItem colour="var(--nf-color-chart-series-corrected)" label="With correction" />
          </div>
        )}
        {children}
      </div>
      <p className="sr-only">
        Frequency response from 20 Hz to 20 kHz, ±18 dB. Lines are corrected, target and measured
        where present. Values are also available in the Sound tab.
      </p>
      {headroomLabel && !title && (
        <div className="mt-1.5 flex justify-end">
          <span className="nf-meta">{headroomLabel}</span>
        </div>
      )}
    </figure>
  )
}

function LegendItem({
  colour,
  label,
  dashed = false,
}: {
  colour: string
  label: string
  dashed?: boolean
}) {
  return (
    <span className="flex items-center gap-1.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
      <span
        className="inline-block h-[1.5px] w-3.5"
        style={{
          background: dashed
            ? `repeating-linear-gradient(to right, ${colour} 0 4px, transparent 4px 6px)`
            : colour,
        }}
        aria-hidden="true"
      />
      {label}
    </span>
  )
}
