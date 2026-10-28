import { useEffect, useRef } from 'react'
import { approximateResponse, formatHz } from '../lib/eq'
import { GRAPHIC_FREQUENCIES, type GlobalEq, type ResponsePoint } from '../types'

interface ResponseCurveProps {
  settings: GlobalEq
  response: ResponsePoint[]
  headroomLabel: string
}

const DB_MIN = -18
const DB_MAX = 18

export function ResponseCurve({ settings, response, headroomLabel }: ResponseCurveProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null)

  useEffect(() => {
    const canvas = canvasRef.current
    const parent = canvas?.parentElement
    if (!canvas || !parent) return

    const draw = () => {
      const width = parent.clientWidth
      const height = parent.clientHeight
      if (width <= 0 || height <= 0) return
      const dpr = window.devicePixelRatio || 1
      canvas.width = Math.round(width * dpr)
      canvas.height = Math.round(height * dpr)
      canvas.style.width = `${width}px`
      canvas.style.height = `${height}px`
      const ctx = canvas.getContext('2d')
      if (!ctx) return
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, width, height)
      ctx.fillStyle = '#0b0c09'
      ctx.fillRect(0, 0, width, height)

      const pad = { left: 36, right: 14, top: 18, bottom: 24 }
      const plotWidth = width - pad.left - pad.right
      const plotHeight = height - pad.top - pad.bottom
      const fMin = 20
      const fMax = 20000
      const x = (frequency: number) =>
        pad.left +
        ((Math.log10(frequency) - Math.log10(fMin)) / (Math.log10(fMax) - Math.log10(fMin))) *
          plotWidth
      const y = (db: number) => pad.top + ((DB_MAX - db) / (DB_MAX - DB_MIN)) * plotHeight

      ctx.font = '9px ui-monospace, Menlo, monospace'
      ctx.textAlign = 'right'
      ctx.textBaseline = 'middle'
      for (const db of [18, 12, 6, 0, -6, -12, -18]) {
        const yy = y(db)
        ctx.strokeStyle = db === 0 ? '#5a503b' : '#25241d'
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.moveTo(pad.left, yy)
        ctx.lineTo(width - pad.right, yy)
        ctx.stroke()
        ctx.fillStyle = db === 0 ? '#c1b394' : '#746b58'
        ctx.fillText(`${db > 0 ? '+' : ''}${db}`, pad.left - 7, yy)
      }

      ctx.textAlign = 'center'
      ctx.textBaseline = 'top'
      for (const frequency of [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000]) {
        const xx = x(frequency)
        ctx.strokeStyle = '#211f18'
        ctx.beginPath()
        ctx.moveTo(xx, pad.top)
        ctx.lineTo(xx, height - pad.bottom)
        ctx.stroke()
        ctx.fillStyle = '#746b58'
        ctx.fillText(formatHz(frequency), xx, height - pad.bottom + 5)
      }

      const points =
        response.length > 1
          ? response
          : Array.from({ length: 240 }, (_, index) => {
              const frequency = 20 * Math.pow(1000, index / 239)
              return { hz: frequency, db: approximateResponse(settings, frequency) }
            })

      const gradient = ctx.createLinearGradient(0, pad.top, 0, height - pad.bottom)
      gradient.addColorStop(0, 'rgba(205,165,96,.22)')
      gradient.addColorStop(1, 'rgba(205,165,96,0)')
      ctx.beginPath()
      ctx.moveTo(x(points[0].hz), y(clamp(points[0].db)))
      for (const point of points.slice(1)) ctx.lineTo(x(point.hz), y(clamp(point.db)))
      ctx.lineTo(x(points[points.length - 1].hz), height - pad.bottom)
      ctx.lineTo(x(points[0].hz), height - pad.bottom)
      ctx.closePath()
      ctx.fillStyle = gradient
      ctx.fill()

      ctx.beginPath()
      points.forEach((point, index) => {
        const xx = x(point.hz)
        const yy = y(clamp(point.db))
        if (index === 0) ctx.moveTo(xx, yy)
        else ctx.lineTo(xx, yy)
      })
      ctx.strokeStyle = 'rgba(224,184,111,.96)'
      ctx.lineWidth = 1.8
      ctx.shadowColor = 'rgba(224,184,111,.38)'
      ctx.shadowBlur = 8
      ctx.stroke()
      ctx.shadowBlur = 0

      if (settings.graphic.enabled) {
        for (const frequency of GRAPHIC_FREQUENCIES) {
          const db = approximateResponse(settings, frequency)
          ctx.beginPath()
          ctx.arc(x(frequency), y(clamp(db)), 2.2, 0, Math.PI * 2)
          ctx.fillStyle = '#0b0c09'
          ctx.fill()
          ctx.strokeStyle = 'rgba(224,184,111,.8)'
          ctx.lineWidth = 1.2
          ctx.stroke()
        }
      }

      if (!settings.enabled) {
        ctx.fillStyle = 'rgba(8,8,6,.62)'
        ctx.fillRect(0, 0, width, height)
        ctx.fillStyle = '#d6c9ad'
        ctx.font = '600 12px ui-sans-serif, system-ui'
        ctx.textAlign = 'center'
        ctx.textBaseline = 'middle'
        ctx.fillText('EQ bypassed', width / 2, height / 2)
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
  }, [response, settings])

  return (
    <section className="p-6">
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[13px] font-medium tracking-[-0.01em]">Response</h2>
      </div>
      <div className="mt-4 h-[250px] overflow-hidden rounded-lg border bg-[#080907]">
        <canvas
          ref={canvasRef}
          aria-label="EQ frequency response"
          className="block h-full w-full"
        />
      </div>
      <div className="mt-2 flex justify-end font-mono text-[9px] text-muted-foreground">
        <span>{headroomLabel}</span>
      </div>
    </section>
  )
}

function clamp(db: number): number {
  return Math.min(DB_MAX, Math.max(DB_MIN, Number.isFinite(db) ? db : 0))
}
