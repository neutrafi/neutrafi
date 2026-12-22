import { useEffect, useRef, type ReactNode } from 'react'
import { useAppearance } from '@/components/AppearanceProvider'
import { approximateResponse, formatHz } from '../lib/eq'
import { GRAPH } from '../lib/eqGraph'
import { GRAPHIC_FREQUENCIES, type GlobalEq, type ResponsePoint } from '../types'
import { parseHex } from '../lib/theme'

export interface ResponseCurveProps {
  settings?: GlobalEq
  response?: ResponsePoint[]
  /** A second line for the right side; `response` is the left side then. */
  responseRight?: ResponsePoint[] | null
  target?: ResponsePoint[]
  measured?: ResponsePoint[]
  /** A second target to compare against, drawn dotted. */
  compare?: ResponsePoint[]
  /** Each measured spot, drawn thin and faint under the averages. */
  spots?: ReadonlyArray<ResponsePoint[]>
  /** The spread across spots, filled between `low` and `high`. */
  band?: { low: ResponsePoint[]; high: ResponsePoint[] } | null
  headroomLabel?: string
  height?: number
  compact?: boolean
  /** Why the curve is not in the sound now, laid over it. */
  overlay?: string
  ariaLabel?: string
  showLegend?: boolean
  /** Short words for screen readers: the key values of this chart. */
  summary?: string
  showNodes?: boolean
  title?: string
  /** Where the correction area fill stops: the plot floor, or 0 dB (EQ editor). */
  fill?: 'floor' | 'zero'
  /** Colours `measured` with that channel's series colour. */
  measuredChannel?: 'left' | 'right'
  /** Colours `response` with that channel's series colour, not the correction accent. */
  responseChannel?: 'left' | 'right'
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

/** `colour` (a hex) at `alpha`, for gradients; unknown formats pass through. */
function withAlpha(colour: string, alpha: number): string {
  const rgb = parseHex(colour)
  return rgb ? `rgba(${rgb.r}, ${rgb.g}, ${rgb.b}, ${alpha})` : colour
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
  responseRight = null,
  target = [],
  measured = [],
  compare = [],
  spots,
  band,
  headroomLabel,
  height = 250,
  compact = false,
  overlay,
  ariaLabel = 'Frequency response',
  showLegend = false,
  summary,
  showNodes = true,
  title,
  fill = 'floor',
  measuredChannel,
  responseChannel = responseRight ? 'left' : undefined,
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

      const chart = cssVar('--nf-color-chart-canvas', 'transparent')
      const gridMinor = cssVar('--nf-color-chart-grid-minor', 'rgba(128, 128, 128, 0.08)')
      const axisLine = cssVar('--nf-color-chart-axis-line', 'rgba(128, 128, 128, 0.3)')
      const axisLabel = cssVar('--nf-color-chart-axis-label', '#8E8E8E')
      const measuredColour = cssVar(
        measuredChannel
          ? `--nf-color-chart-series-${measuredChannel}`
          : '--nf-color-chart-series-measured',
        '#616161',
      )
      const targetColour = cssVar('--nf-color-chart-series-target', '#8E8E8E')
      const compareColour = cssVar('--nf-color-chart-series-right', '#8E8E8E')
      const correctedColour = cssVar(
        responseChannel
          ? `--nf-color-chart-series-${responseChannel}`
          : '--nf-color-chart-series-corrected',
        '#8E8E8E',
      )
      const spotColour = cssVar('--nf-color-text-primary', mode === 'dark' ? '#FFFFFF' : '#000000')
      const surface = cssVar('--nf-color-surface-base', mode === 'dark' ? '#000000' : '#FFFFFF')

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

      // 27-glass-directions drawChart: labels in the UI face (tabular), true minus.
      const sans = cssVar('--nf-font-sans', 'system-ui, sans-serif')
      ctx.font = `${compact ? 10 : 11}px ${sans}`
      ctx.textAlign = 'right'
      ctx.textBaseline = 'middle'
      const dbTicks = compact ? [12, 0, -12] : [18, 9, 0, -9, -18]
      for (const db of dbTicks) {
        const yy = y(db)
        ctx.strokeStyle = db === 0 ? axisLine : gridMinor
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.moveTo(pad.left, yy)
        ctx.lineTo(width - pad.right, yy)
        ctx.stroke()
        if (!compact || db === 0) {
          ctx.fillStyle = axisLabel
          ctx.fillText(db > 0 ? `+${db}` : db < 0 ? `−${-db}` : '0', pad.left - 8, yy)
        }
      }

      // Decade lines only; every labelled frequency gets a caption.
      ctx.strokeStyle = gridMinor
      ctx.lineWidth = 1
      for (const frequency of [100, 1000, 10000]) {
        const xx = x(frequency)
        ctx.beginPath()
        ctx.moveTo(xx, pad.top)
        ctx.lineTo(xx, canvasHeight - pad.bottom)
        ctx.stroke()
      }
      ctx.textBaseline = 'top'
      const frequencyTicks = compact
        ? [20, 100, 1000, 10000, 20000]
        : [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000]
      for (const frequency of frequencyTicks) {
        // In a narrow graph 10k would touch 20k.
        if (frequency === 10000 && plotWidth < 340) continue
        ctx.textAlign = frequency === 20 ? 'left' : frequency === 20000 ? 'right' : 'center'
        ctx.fillStyle = axisLabel
        ctx.fillText(formatHz(frequency), x(frequency), canvasHeight - pad.bottom + 8)
      }

      // Axis units sit above the plot, unless a legend already uses that corner.
      if (!compact && !showLegend) {
        ctx.font = `10px ${sans}`
        ctx.textBaseline = 'bottom'
        ctx.textAlign = 'right'
        ctx.fillText('dB', pad.left - 8, pad.top - 10)
        ctx.fillText('Hz', width - pad.right, pad.top - 10)
      }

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
        glow = 0,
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
        if (glow > 0) {
          // Canvas shadows ignore the transform, so blur is in device pixels.
          // A wide halo under a tight glow; light mode glows less (design glowK 0.65).
          const k = mode === 'dark' ? 1 : 0.65
          ctx.shadowColor = withAlpha(colour, 0.35 * k)
          ctx.shadowBlur = glow * 2 * dpr
          ctx.stroke()
          ctx.shadowColor = withAlpha(colour, 0.7 * k)
          ctx.shadowBlur = glow * dpr
        }
        ctx.stroke()
        ctx.restore()
      }

      // Correction area: the accent fading from the curve down (direction A),
      // or, in the EQ editor, between the curve and 0 dB (29-eq-options). Two
      // sides are two bare lines: one fill would speak for the left only.
      if (samples.length > 1 && !compact && !responseRight) {
        const base = fill === 'zero' ? y(0) : canvasHeight - pad.bottom
        ctx.save()
        ctx.beginPath()
        samples.forEach((point, index) => {
          const xx = x(point.hz)
          const yy = y(clamp(point.db))
          if (index === 0) ctx.moveTo(xx, yy)
          else ctx.lineTo(xx, yy)
        })
        ctx.lineTo(x(samples[samples.length - 1].hz), base)
        ctx.lineTo(x(samples[0].hz), base)
        ctx.closePath()
        // Floor fill fades from the curve's peak; a 0 dB fill spans the plot so cuts stay visible.
        const top =
          fill === 'zero' ? pad.top : Math.min(...samples.map((point) => y(clamp(point.db))))
        const area = ctx.createLinearGradient(0, top, 0, canvasHeight - pad.bottom)
        // Fast falloff so the area reads as light under the curve, not a slab.
        area.addColorStop(0, withAlpha(correctedColour, 0.28))
        area.addColorStop(0.45, withAlpha(correctedColour, 0.08))
        area.addColorStop(1, withAlpha(correctedColour, 0))
        ctx.fillStyle = area
        ctx.fill()
        ctx.restore()
      }

      if (band && band.low.length > 1 && band.high.length > 1) {
        ctx.save()
        ctx.beginPath()
        band.high.forEach((point, index) => {
          if (index === 0) ctx.moveTo(x(point.hz), y(clamp(point.db)))
          else ctx.lineTo(x(point.hz), y(clamp(point.db)))
        })
        for (const point of [...band.low].reverse()) ctx.lineTo(x(point.hz), y(clamp(point.db)))
        ctx.closePath()
        ctx.globalAlpha = mode === 'dark' ? 0.16 : 0.13
        ctx.fillStyle = spotColour
        ctx.fill()
        ctx.restore()
      }
      if (spots && spots.length > 0) {
        ctx.save()
        ctx.globalAlpha = 0.22
        for (const spot of spots) drawSeries(spot, spotColour, 0.8)
        ctx.restore()
      }

      drawSeries(measured, measuredColour, 1.5)
      drawSeries(compare, compareColour, 1.5, [2, 4])
      drawSeries(target, targetColour, 1.5, [6, 5])
      drawSeries(samples, correctedColour, 2.5, [], compact ? 6 : 12)
      if (responseRight) {
        drawSeries(responseRight, cssVar('--nf-color-chart-series-right', '#8E8E8E'), 2, [7, 5])
      }

      if (showNodes && settings?.graphic.enabled && response.length > 1 && !compact) {
        for (const frequency of GRAPHIC_FREQUENCIES) {
          const db = interpolate(response, frequency)
          ctx.beginPath()
          ctx.arc(x(frequency), y(clamp(db)), 2.2, 0, Math.PI * 2)
          ctx.fillStyle = surface
          ctx.fill()
          ctx.strokeStyle = correctedColour
          ctx.lineWidth = 1.2
          ctx.stroke()
        }
      }

      if (overlay) {
        // Fade what is drawn instead of painting over it, so the card shows through,
        // and clear a rim for the words: the curve often runs through the middle.
        ctx.globalCompositeOperation = 'destination-out'
        ctx.fillStyle = 'rgba(0, 0, 0, 0.72)'
        ctx.fillRect(0, 0, width, canvasHeight)
        ctx.font = `600 ${compact ? 10 : 12}px ui-sans-serif, system-ui`
        ctx.textAlign = 'center'
        ctx.textBaseline = 'middle'
        ctx.lineWidth = 8
        ctx.lineJoin = 'round'
        ctx.strokeStyle = '#000000'
        ctx.strokeText(overlay, width / 2, canvasHeight / 2)
        ctx.globalCompositeOperation = 'source-over'
        ctx.fillStyle = cssVar('--nf-color-text-primary', '#FFFFFF')
        ctx.fillText(overlay, width / 2, canvasHeight / 2)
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
  }, [
    response,
    responseRight,
    settings,
    target,
    measured,
    compare,
    spots,
    band,
    compact,
    overlay,
    mode,
    accent,
    contrast,
    showNodes,
    showLegend,
    fill,
    measuredChannel,
    responseChannel,
  ])

  return (
    <figure className="m-0">
      {title && (
        <figcaption className="mb-2 flex items-baseline justify-between gap-2">
          <span className="text-[13px] font-medium">{title}</span>
          {headroomLabel && <span className="nf-meta">{headroomLabel}</span>}
        </figcaption>
      )}
      <div className="relative overflow-hidden" style={{ height }}>
        <canvas
          ref={canvasRef}
          aria-label={overlay ? `${ariaLabel}. ${overlay}.` : ariaLabel}
          className="block h-full w-full"
          role="img"
        />
        {responseRight && (
          <div className="pointer-events-none absolute right-2 top-1 flex gap-x-3">
            <LegendItem colour="var(--nf-color-chart-series-left)" label="Left" />
            <LegendItem colour="var(--nf-color-chart-series-right)" label="Right" dashed />
          </div>
        )}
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
        {summary ? `${summary} ` : ''}Frequency response from 20 Hz to 20 kHz, ±18 dB. Lines are{' '}
        {responseRight ? 'left and right' : 'corrected'}, target and measured where present.
      </p>
      {headroomLabel && !title && (
        <div className="mt-1.5 flex justify-end">
          <span className="nf-meta">{headroomLabel}</span>
        </div>
      )}
    </figure>
  )
}

export function LegendItem({
  colour,
  label,
  dashed = false,
  dotted = false,
}: {
  colour: string
  label: string
  dashed?: boolean
  dotted?: boolean
}) {
  return (
    <span className="flex items-center gap-1.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
      <span
        className="inline-block h-[1.5px] w-3.5"
        style={{
          background: dotted
            ? `repeating-linear-gradient(to right, ${colour} 0 2px, transparent 2px 4px)`
            : dashed
              ? `repeating-linear-gradient(to right, ${colour} 0 4px, transparent 4px 6px)`
              : colour,
        }}
        aria-hidden="true"
      />
      {label}
    </span>
  )
}
