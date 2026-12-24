import {
  useEffect,
  useId,
  useRef,
  useState,
  type ChangeEvent,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
} from 'react'
import { Download, Upload } from 'lucide-react'
import { LegendItem, ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import {
  DEFAULT_SMOOTHING_INDEX,
  KEY_STEP_DB,
  SMOOTHING_OCTAVES,
  addPoint,
  curveFromCard,
  fitToEditor,
  movePoint,
  pointLabel,
  smoothCurve,
  smoothingLabel,
  toCustomCurve,
  type CurvePoint,
} from '@/lib/customCurve'
import { freqToX, gainToY, xToFreq, yToGain, type Size } from '@/lib/eqGraph'
import { exportTarget } from '@/lib/eqLibrary'
import { roomTargetParseCurve } from '@/lib/roomApi'
import {
  MAX_SAVED_TARGET_NAME_CHARS,
  buildRoomTarget,
  normalizeRoomTarget,
} from '@/lib/roomTargets'
import type { RoomTarget } from '@/types'
import { useRoomTargetCurve } from './useRoomTargetCatalog'

const GRAPH_HEIGHT = 262
/** Used until the overlay is measured (and in tests, where layout is empty). */
const FALLBACK_SIZE: Size = { width: 640, height: GRAPH_HEIGHT }

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** What is typed and drawn in the editor and not saved yet. */
export interface CustomTargetDraft {
  points: CurvePoint[]
  name: string
  smoothing: number
}

export interface CustomTargetEditorProps {
  /** The target to start from: its card is the base; a custom curve on it is edited. */
  base: RoomTarget
  /** The base card's name, for "Based on …" and "Reset to …". */
  baseName: string
  initialName?: string
  /** A draft to go on with, and where to keep it while the editor is closed. */
  draft?: CustomTargetDraft
  onDraft?: (draft: CustomTargetDraft) => void
  /** Save the target under a name. Rejects with a message to show. */
  onSave: (name: string, target: RoomTarget) => Promise<void>
  onCancel: () => void
}

/**
 * Custom target: draw a curve from a card by dragging points, or import a REW
 * house curve or CSV file, then save it by name. Fine-tune and add-ons of the
 * base target stay on top.
 */
export function CustomTargetEditor({
  base,
  baseName,
  initialName = '',
  draft,
  onDraft,
  onSave,
  onCancel,
}: CustomTargetEditorProps) {
  const ids = useId()
  const cardCurve = useRoomTargetCurve(buildRoomTarget(base.preset))
  const [points, setPoints] = useState<CurvePoint[] | null>(
    () => draft?.points ?? (base.custom ? fitToEditor(base.custom.points) : null),
  )
  const [name, setName] = useState(draft?.name ?? initialName)
  const [smoothing, setSmoothing] = useState(draft?.smoothing ?? DEFAULT_SMOOTHING_INDEX)
  const [active, setActive] = useState<number | null>(null)
  const [dragging, setDragging] = useState<number | null>(null)
  const [importError, setImportError] = useState<string | null>(null)
  const [exportError, setExportError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [size, setSize] = useState<Size>(FALLBACK_SIZE)
  const overlayRef = useRef<SVGSVGElement>(null)
  const fileRef = useRef<HTMLInputElement>(null)
  const pointRefs = useRef<(SVGCircleElement | null)[]>([])

  // A new curve starts from the card once its curve has loaded.
  if (points === null && cardCurve.length > 0) setPoints(curveFromCard(cardCurve))

  useEffect(() => {
    if (points) onDraft?.({ points, name, smoothing })
  }, [points, name, smoothing, onDraft])

  useEffect(() => {
    const el = overlayRef.current
    if (!el) return
    const measure = () => {
      const rect = el.getBoundingClientRect()
      if (rect.width <= 0 || rect.height <= 0) return
      setSize((previous) =>
        previous.width === rect.width && previous.height === rect.height
          ? previous
          : { width: rect.width, height: rect.height },
      )
    }
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  const curve = points ?? []
  const octaves = SMOOTHING_OCTAVES[smoothing]
  const drawn = smoothCurve(curve, octaves)
  const focused = active !== null ? curve[active] : undefined

  const local = (event: PointerEvent<SVGElement>) => {
    const rect = overlayRef.current?.getBoundingClientRect()
    return { x: event.clientX - (rect?.left ?? 0), y: event.clientY - (rect?.top ?? 0) }
  }

  const onPointerMove = (event: PointerEvent<SVGSVGElement>) => {
    if (dragging === null || !points) return
    const { x, y } = local(event)
    setPoints(movePoint(points, dragging, { hz: xToFreq(x, size), db: yToGain(y, size) }))
  }

  const endDrag = () => setDragging(null)

  const onDoubleClick = (event: MouseEvent<SVGSVGElement>) => {
    if (!points) return
    const rect = overlayRef.current?.getBoundingClientRect()
    const added = addPoint(points, xToFreq(event.clientX - (rect?.left ?? 0), size))
    if (!added) return
    setPoints(added.points)
    setActive(added.index)
  }

  const onKeyDown = (event: KeyboardEvent<SVGCircleElement>, index: number) => {
    if (!points) return
    const step =
      event.key === 'ArrowUp' || event.key === 'ArrowRight'
        ? KEY_STEP_DB
        : event.key === 'ArrowDown' || event.key === 'ArrowLeft'
          ? -KEY_STEP_DB
          : 0
    if (step === 0) return
    event.preventDefault()
    setActive(index)
    setPoints(movePoint(points, index, { db: points[index].db + step }))
  }

  const onImport = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0]
    event.target.value = ''
    if (!file) return
    setImportError(null)
    try {
      const parsed = await roomTargetParseCurve(await file.text())
      const fitted = fitToEditor(parsed.points)
      if (fitted.length < 2)
        throw new Error('the curve has fewer than 2 points from 20 Hz to 20 kHz')
      setPoints(fitted)
      setActive(null)
      if (!name.trim())
        setName(file.name.replace(/\.[^.]+$/, '').slice(0, MAX_SAVED_TARGET_NAME_CHARS))
    } catch (error) {
      setImportError(message(error))
    }
  }

  const onExport = async () => {
    const stored = toCustomCurve(curve)
    if (!stored) return
    setExportError(null)
    try {
      await exportTarget(stored, name.trim() || 'Custom target')
    } catch (error) {
      setExportError(message(error))
    }
  }

  const save = async () => {
    const stored = toCustomCurve(curve)
    if (!stored) return
    setSaving(true)
    setSaveError(null)
    try {
      await onSave(name, { ...normalizeRoomTarget(base), custom: stored })
    } catch (error) {
      setSaveError(message(error))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="flex flex-col gap-4" data-testid="custom-target-editor">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-[16px] font-semibold leading-6">Custom target</h2>
        <span className="nf-meta">Based on {baseName}</span>
      </div>

      <section className="nf-card p-5" aria-label="Custom target">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <label className="flex items-center gap-3 text-[12.5px] font-semibold">
            Name
            <Input
              value={name}
              maxLength={MAX_SAVED_TARGET_NAME_CHARS}
              placeholder="My living room"
              onChange={(event) => setName(event.target.value)}
              className="h-8 w-[240px] text-[12.5px] font-normal"
            />
          </label>
          <div className="flex items-center gap-2">
            <input
              ref={fileRef}
              type="file"
              accept=".txt,.csv,.frd,text/plain,text/csv"
              className="sr-only"
              tabIndex={-1}
              aria-label="Curve file"
              data-testid="custom-target-file"
              onChange={(event) => void onImport(event)}
            />
            <Button variant="secondary" size="sm" onClick={() => fileRef.current?.click()}>
              <Upload className="h-3.5 w-3.5" aria-hidden="true" />
              Import REW or CSV
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void onExport()}
              disabled={!points}
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              Export
            </Button>
          </div>
        </div>
        {importError && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            Could not import: {importError}
          </p>
        )}
        {exportError && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            Could not export: {exportError}
          </p>
        )}

        <div className="mt-4">
          <ResponseCurve
            response={drawn}
            target={cardCurve}
            height={GRAPH_HEIGHT}
            ariaLabel={`Custom target and ${baseName}`}
          >
            <svg
              ref={overlayRef}
              className="absolute inset-0 h-full w-full touch-none"
              role="group"
              aria-label="Curve points"
              onPointerMove={onPointerMove}
              onPointerUp={endDrag}
              onPointerCancel={endDrag}
              onDoubleClick={onDoubleClick}
            >
              {curve.map((point, index) => {
                const selected = index === active
                return (
                  <circle
                    key={index}
                    ref={(el) => {
                      pointRefs.current[index] = el
                    }}
                    cx={freqToX(point.hz, size)}
                    cy={gainToY(point.db, size)}
                    r={selected ? 7 : 5}
                    tabIndex={0}
                    role="slider"
                    aria-label={pointLabel(point)}
                    aria-valuemin={-12}
                    aria-valuemax={12}
                    aria-valuenow={point.db}
                    aria-valuetext={pointLabel(point)}
                    data-testid="custom-target-point"
                    className="cursor-grab outline-none"
                    fill={
                      selected
                        ? 'var(--nf-color-chart-series-corrected)'
                        : 'var(--nf-color-surface-base)'
                    }
                    stroke={
                      selected
                        ? 'var(--nf-color-text-primary)'
                        : 'var(--nf-color-chart-series-corrected)'
                    }
                    strokeWidth={2}
                    onFocus={() => setActive(index)}
                    onKeyDown={(event) => onKeyDown(event, index)}
                    onDoubleClick={(event) => event.stopPropagation()}
                    onPointerDown={(event) => {
                      event.preventDefault()
                      event.currentTarget.setPointerCapture?.(event.pointerId)
                      setActive(index)
                      setDragging(index)
                      pointRefs.current[index]?.focus()
                    }}
                  />
                )
              })}
            </svg>
            {focused && (
              <span
                className="nf-tag pointer-events-none absolute"
                data-testid="custom-target-cursor"
                style={{
                  left: Math.min(freqToX(focused.hz, size) + 12, size.width - 120),
                  top: Math.max(0, gainToY(focused.db, size) - 30),
                }}
              >
                {pointLabel(focused).replace(', ', ' · ')}
              </span>
            )}
          </ResponseCurve>
        </div>
        <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1">
          <LegendItem colour="var(--nf-color-chart-series-corrected)" label="Custom" />
          <LegendItem colour="var(--nf-color-chart-series-target)" label={baseName} dashed />
        </div>
      </section>

      <section className="nf-card p-5" aria-label="Smoothing">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-4">
            <label className="text-[12.5px] font-semibold" htmlFor={`${ids}-smoothing`}>
              Smoothing
            </label>
            <Slider
              id={`${ids}-smoothing`}
              className="w-[260px]"
              min={0}
              max={SMOOTHING_OCTAVES.length - 1}
              step={1}
              value={[smoothing]}
              onValueChange={([value]) => setSmoothing(value)}
              thumbLabel="Smoothing"
            />
            <span className="font-mono text-[12.5px] tabular-nums text-[var(--nf-color-text-secondary)]">
              {smoothingLabel(octaves)}
            </span>
          </div>
          <Button
            variant="ghost"
            size="sm"
            disabled={cardCurve.length === 0}
            onClick={() => {
              setPoints(curveFromCard(cardCurve))
              setActive(null)
            }}
          >
            Reset to {baseName}
          </Button>
        </div>
        <p className="mt-2 text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Drag a point to move it. Double-click the line to add one.
        </p>
        <p className="text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Smoothing only smooths the drawing. It does not change the target or the sound.
        </p>
      </section>

      <div className="flex flex-wrap items-center justify-end gap-3">
        {saveError && (
          <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
            {saveError}
          </p>
        )}
        <Button variant="ghost" size="sm" onClick={onCancel}>
          Cancel
        </Button>
        <Button
          size="sm"
          onClick={() => void save()}
          disabled={saving || !points || name.trim().length === 0}
          title={name.trim() ? undefined : 'Enter a name first.'}
        >
          {saving ? 'Saving…' : 'Save target'}
        </Button>
      </div>
    </div>
  )
}
