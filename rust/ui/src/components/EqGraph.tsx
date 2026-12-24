import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from 'react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { formatDb } from '@/lib/eq'
import {
  bandAtPoint,
  canAddBand,
  clampField,
  dragFrequency,
  dragGain,
  freqToX,
  gainToY,
  KIND_NAMES,
  kindUsesGain,
  qFromWheel,
  roundQ,
  stepFrequency,
  stepGain,
  stepQ,
  type Size,
} from '@/lib/eqGraph'
import { modifierName } from '@/lib/shortcuts'
import { cn } from '@/lib/utils'
import { type GlobalEq, type ParametricBand, type ResponsePoint } from '@/types'

export interface EqGraphProps {
  settings: GlobalEq
  response: ResponsePoint[]
  /** The right side, when it differs from the left. */
  responseRight?: ResponsePoint[] | null
  selected: number | null
  onSelect: (index: number | null) => void
  /** Live, local-only update (drag, wheel, keys). */
  onPreview: (index: number, patch: Partial<ParametricBand>) => void
  /** Send the previewed values to the engine. */
  onCommit: () => void
  onAdd: (band: ParametricBand) => void
  onRemove: (index: number) => void
  height?: number
}

const COMMIT_DELAY_MS = 250

export function describeBand(band: ParametricBand, index: number): string {
  const kind = KIND_NAMES[band.kind]
  const gain = kindUsesGain(band.kind) ? `, ${formatDb(band.gainDb)} dB` : ''
  return `Band ${index + 1}, ${kind}, ${formatHzFull(band.frequencyHz)}${gain}, Q ${band.q.toFixed(2)}`
}

function formatHzFull(hz: number): string {
  return hz >= 1000 ? `${Number((hz / 1000).toFixed(2))} kHz` : `${Number(hz.toFixed(1))} Hz`
}

/** "+3.5", "−2.0" or "0.0": a true minus sign, as in the design. */
export function signedDb(db: number): string {
  const text = formatDb(db)
  return Number(text) > 0 ? `+${text}` : text.replace('-', '−')
}

interface Drag {
  index: number
  pointerId: number
  /** Where the pointer and the band were when this drag, or its mode, began. */
  startX: number
  startY: number
  start: ParametricBand
  /** Alt changes Q in place of frequency and gain. */
  alt: boolean
  pinchStart: { dist: number; q: number } | null
}

export function EqGraph({
  settings,
  response,
  responseRight,
  selected,
  onSelect,
  onPreview,
  onCommit,
  onAdd,
  onRemove,
  height = 300,
}: EqGraphProps) {
  const bands = settings.parametric.bands
  const overlayRef = useRef<HTMLDivElement>(null)
  const [size, setSize] = useState<Size>({ width: 0, height: 0 })
  const bandsRef = useRef(bands)
  const sizeRef = useRef(size)
  const drag = useRef<Drag | null>(null)
  const pointers = useRef(new Map<number, { x: number; y: number }>())
  const frame = useRef<number | null>(null)
  const queued = useRef<{ x: number; y: number; alt: boolean } | null>(null)
  const commitTimer = useRef<number | null>(null)
  const [dragging, setDragging] = useState<number | null>(null)

  useEffect(() => {
    bandsRef.current = bands
    sizeRef.current = size
  })

  useEffect(() => {
    const el = overlayRef.current
    if (!el) return
    const measure = () => {
      const rect = el.getBoundingClientRect()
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

  const scheduleCommit = useCallback(() => {
    if (commitTimer.current !== null) window.clearTimeout(commitTimer.current)
    commitTimer.current = window.setTimeout(() => {
      commitTimer.current = null
      onCommit()
    }, COMMIT_DELAY_MS)
  }, [onCommit])

  const onCommitRef = useRef(onCommit)
  useEffect(() => {
    onCommitRef.current = onCommit
  })
  useEffect(
    () => () => {
      if (frame.current !== null) cancelAnimationFrame(frame.current)
      if (commitTimer.current !== null) window.clearTimeout(commitTimer.current)
      // Nothing else sends an edit that is only previewed.
      if (commitTimer.current !== null || drag.current) onCommitRef.current()
    },
    [],
  )

  const applyMove = useCallback(() => {
    frame.current = null
    const move = queued.current
    const current = drag.current
    queued.current = null
    if (!move || !current) return
    const band = bandsRef.current[current.index]
    if (!band) return
    if (move.alt !== current.alt) {
      Object.assign(current, { alt: move.alt, startX: move.x, startY: move.y, start: band })
    }
    const { start } = current
    const dy = move.y - current.startY
    if (move.alt) {
      const q = roundQ(clampField('q', start.q * Math.pow(2, -dy / 60)).value)
      if (q !== band.q) onPreview(current.index, { q })
      return
    }
    const view = sizeRef.current
    const patch: Partial<ParametricBand> = {}
    const frequencyHz = dragFrequency(start.frequencyHz, move.x - current.startX, view)
    if (frequencyHz !== band.frequencyHz) patch.frequencyHz = frequencyHz
    if (kindUsesGain(band.kind)) {
      const gainDb = dragGain(start.gainDb, dy, view)
      if (gainDb !== band.gainDb) patch.gainDb = gainDb
    }
    if (Object.keys(patch).length > 0) onPreview(current.index, patch)
  }, [onPreview])

  const queueMove = (x: number, y: number, alt: boolean) => {
    queued.current = { x, y, alt }
    if (frame.current === null) frame.current = requestAnimationFrame(applyMove)
  }

  const local = (event: { clientX: number; clientY: number }) => {
    const rect = overlayRef.current!.getBoundingClientRect()
    return { x: event.clientX - rect.left, y: event.clientY - rect.top }
  }

  const onNodePointerDown = (event: PointerEvent<HTMLDivElement>, index: number) => {
    if (event.pointerType === 'mouse' && event.button !== 0) return
    const band = bands[index]
    if (!band) return
    onSelect(index)
    if (drag.current) return
    const point = local(event)
    drag.current = {
      index,
      pointerId: event.pointerId,
      startX: point.x,
      startY: point.y,
      start: band,
      alt: event.altKey,
      pinchStart: null,
    }
    setDragging(index)
    try {
      event.currentTarget.setPointerCapture(event.pointerId)
    } catch {
      // Synthetic events may lack an active pointer.
    }
  }

  const onOverlayPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    pointers.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
    const current = drag.current
    if (current && pointers.current.size === 2 && !current.pinchStart) {
      const [a, b] = [...pointers.current.values()]
      const band = bandsRef.current[current.index]
      current.pinchStart = {
        dist: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)),
        q: band?.q ?? 1,
      }
    }
  }

  const onOverlayPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (pointers.current.has(event.pointerId)) {
      pointers.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
    }
    const current = drag.current
    if (!current) return
    if (current.pinchStart && pointers.current.size >= 2) {
      const [a, b] = [...pointers.current.values()]
      const ratio = Math.hypot(a.x - b.x, a.y - b.y) / current.pinchStart.dist
      const q = roundQ(clampField('q', current.pinchStart.q * ratio).value)
      const band = bandsRef.current[current.index]
      if (band && q !== band.q) onPreview(current.index, { q })
      return
    }
    if (event.pointerId !== current.pointerId) return
    const point = local(event)
    queueMove(point.x, point.y, event.altKey)
  }

  const endPointer = (event: PointerEvent<HTMLDivElement>) => {
    pointers.current.delete(event.pointerId)
    const current = drag.current
    if (!current || event.pointerId !== current.pointerId) return
    if (frame.current !== null) {
      cancelAnimationFrame(frame.current)
      frame.current = null
    }
    if (queued.current && event.type === 'pointerup') applyMove()
    queued.current = null
    drag.current = null
    pointers.current.clear()
    setDragging(null)
    if (commitTimer.current !== null) {
      window.clearTimeout(commitTimer.current)
      commitTimer.current = null
    }
    onCommit()
  }

  // Wheel / trackpad pinch over a node adjusts Q. Needs a non-passive listener.
  const wheelQ = useRef<{ index: number; q: number } | null>(null)
  useEffect(() => {
    const el = overlayRef.current
    if (!el) return
    const onWheel = (event: WheelEvent) => {
      const node = (event.target as HTMLElement).closest<HTMLElement>('[data-band-index]')
      if (!node) return
      const index = Number(node.dataset.bandIndex)
      const band = bandsRef.current[index]
      if (!band) return
      event.preventDefault()
      onSelect(index)
      // Carry the unrounded Q between events: rounding each one to 0.01 would
      // swallow slow trackpad scrolls.
      const kept = wheelQ.current
      const start = kept?.index === index && roundQ(kept.q) === band.q ? kept.q : band.q
      const raw = qFromWheel(start, event.deltaY, event.ctrlKey)
      wheelQ.current = { index, q: raw }
      const q = roundQ(raw)
      if (q !== band.q) {
        onPreview(index, { q })
        scheduleCommit()
      }
    }
    // WebKit (the macOS app) reports a trackpad pinch as gesture events with a
    // `scale`, not as ctrl+wheel like Chromium.
    // At most one preview per frame: WebKit drops magnify events that arrive
    // while the main thread is busy, and the scale they carried is lost.
    let pinch: { index: number; q: number; scale: number } | null = null
    let pinchFrame: number | null = null
    const applyPinch = () => {
      pinchFrame = null
      if (!pinch) return
      const q = roundQ(clampField('q', pinch.q * pinch.scale).value)
      const band = bandsRef.current[pinch.index]
      if (band && q !== band.q) {
        onPreview(pinch.index, { q })
        scheduleCommit()
      }
    }
    const onGestureStart = (event: Event) => {
      const node = (event.target as HTMLElement).closest<HTMLElement>('[data-band-index]')
      const index = Number(node?.dataset.bandIndex)
      const band = node ? bandsRef.current[index] : undefined
      if (!band) return
      event.preventDefault()
      onSelect(index)
      pinch = { index, q: band.q, scale: 1 }
    }
    const onGestureChange = (event: Event) => {
      if (!pinch) return
      event.preventDefault()
      pinch.scale = (event as Event & { scale?: number }).scale ?? pinch.scale
      if (pinchFrame === null) pinchFrame = requestAnimationFrame(applyPinch)
    }
    const onGestureEnd = (event: Event) => {
      if (!pinch) return
      pinch.scale = (event as Event & { scale?: number }).scale ?? pinch.scale
      if (pinchFrame !== null) cancelAnimationFrame(pinchFrame)
      applyPinch()
      pinch = null
    }
    el.addEventListener('wheel', onWheel, { passive: false })
    el.addEventListener('gesturestart', onGestureStart)
    el.addEventListener('gesturechange', onGestureChange)
    el.addEventListener('gestureend', onGestureEnd)
    return () => {
      if (pinchFrame !== null) cancelAnimationFrame(pinchFrame)
      el.removeEventListener('wheel', onWheel)
      el.removeEventListener('gesturestart', onGestureStart)
      el.removeEventListener('gesturechange', onGestureChange)
      el.removeEventListener('gestureend', onGestureEnd)
    }
  }, [onPreview, onSelect, scheduleCommit])

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>, index: number) => {
    const band = bands[index]
    if (!band) return
    const fine = event.shiftKey
    const patch: Partial<ParametricBand> = {}
    switch (event.key) {
      case 'ArrowLeft':
      case 'ArrowRight': {
        if (event.altKey) {
          patch.q = stepQ(band.q, event.key === 'ArrowRight' ? 1 : -1, fine)
        } else {
          patch.frequencyHz = stepFrequency(
            band.frequencyHz,
            event.key === 'ArrowRight' ? 1 : -1,
            fine,
          )
        }
        break
      }
      case 'ArrowUp':
      case 'ArrowDown': {
        const direction = event.key === 'ArrowUp' ? 1 : -1
        if (event.altKey) patch.q = stepQ(band.q, direction, fine)
        else if (kindUsesGain(band.kind)) patch.gainDb = stepGain(band.gainDb, direction, fine)
        break
      }
      case 'Delete':
      case 'Backspace':
        event.preventDefault()
        onRemove(index)
        return
      default:
        return
    }
    event.preventDefault()
    if (Object.keys(patch).length > 0) {
      onPreview(index, patch)
      scheduleCommit()
    }
  }

  const onDoubleClickEmpty = (event: React.MouseEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || !canAddBand(bands.length)) return
    const point = local(event)
    onAdd(bandAtPoint(point.x, point.y, size))
  }

  const ready = size.width > 0
  const tipBand = selected !== null ? bands[selected] : undefined
  const tip =
    ready && tipBand
      ? {
          x: freqToX(tipBand.frequencyHz, size),
          y: gainToY(kindUsesGain(tipBand.kind) ? tipBand.gainDb : 0, size),
        }
      : null

  return (
    <ResponseCurve
      settings={settings}
      response={response}
      responseRight={responseRight}
      height={height}
      ariaLabel="EQ frequency response"
      showNodes={false}
      fill="zero"
    >
      <div
        ref={overlayRef}
        role="group"
        aria-label="EQ bands"
        aria-describedby="eq-graph-help"
        data-testid="eq-graph"
        className="absolute inset-0"
        onPointerDown={onOverlayPointerDown}
        onPointerMove={onOverlayPointerMove}
        onPointerUp={endPointer}
        onPointerCancel={endPointer}
        onDoubleClick={onDoubleClickEmpty}
      >
        {ready &&
          bands.map((band, index) => {
            const gainBand = kindUsesGain(band.kind)
            const left = freqToX(band.frequencyHz, size)
            const top = gainToY(gainBand ? band.gainDb : 0, size)
            const isSelected = selected === index
            return (
              <div
                key={index}
                role="slider"
                tabIndex={0}
                data-testid={`eq-node-${index}`}
                data-band-index={index}
                data-selected={isSelected}
                aria-label={describeBand(band, index)}
                aria-orientation="vertical"
                aria-valuemin={-24}
                aria-valuemax={24}
                aria-valuenow={gainBand ? Number(band.gainDb.toFixed(1)) : 0}
                aria-valuetext={describeBand(band, index)}
                aria-keyshortcuts="ArrowLeft ArrowRight ArrowUp ArrowDown Alt+ArrowUp Alt+ArrowDown Delete"
                className={cn(
                  'group absolute flex h-8 w-8 -translate-x-1/2 -translate-y-1/2 touch-none cursor-grab items-center justify-center rounded-full outline-none',
                  'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--nf-color-focus-ring)]',
                  dragging === index && 'cursor-grabbing',
                  !band.enabled && 'opacity-50',
                )}
                style={{ left, top }}
                onPointerDown={(event) => onNodePointerDown(event, index)}
                onFocus={() => onSelect(index)}
                onKeyDown={(event) => onKeyDown(event, index)}
                onDoubleClick={(event) => {
                  event.stopPropagation()
                  if (gainBand && band.gainDb !== 0) {
                    onPreview(index, { gainDb: 0 })
                    onCommit()
                  }
                }}
              >
                <span
                  className="nf-eq-node pointer-events-none"
                  data-selected={isSelected}
                  aria-hidden="true"
                >
                  {index + 1}
                </span>
              </div>
            )
          })}
        {tip && tipBand && (
          // Readout for the selected node; flips sides near the plot edges.
          <div
            className="nf-glass-tip pointer-events-none absolute"
            style={{
              left: tip.x,
              top: tip.y,
              transform: `translate(${tip.x > size.width * 0.66 ? 'calc(-100% - 18px)' : '18px'}, ${tip.y < 56 ? '14px' : 'calc(-100% - 14px)'})`,
            }}
            aria-hidden="true"
            data-testid="eq-node-tip"
          >
            <span>{formatHzFull(tipBand.frequencyHz)}</span>
            {kindUsesGain(tipBand.kind) && <span>{signedDb(tipBand.gainDb)} dB</span>}
            <span className="font-medium text-[var(--nf-color-text-secondary)]">
              Q {tipBand.q.toFixed(1)}
            </span>
          </div>
        )}
      </div>
    </ResponseCurve>
  )
}

export function EqGraphHelp() {
  const alt = modifierName('Alt')
  return (
    <p id="eq-graph-help" className="nf-meta leading-4">
      Drag a node to set frequency and gain. Scroll or pinch over a node, or hold {alt} while
      dragging, to change Q. Double-click empty space to add a band; double-click a node to reset
      its gain. Arrow keys nudge (Shift for fine steps, {alt} for Q); Delete removes.
    </p>
  )
}
