import type { FilterKind, ParametricBand } from '../types'

/** Limits mirrored from nf-eq (`crates/nf-eq/src/lib.rs`). Keep in sync. */
export const EQ_LIMITS = {
  freqMin: 1,
  freqMax: 24000,
  gainMin: -24,
  gainMax: 24,
  qMin: 0.1,
  qMax: 18,
  maxBands: 16,
  preampMin: -24,
  preampMax: 24,
} as const

/** Visible axis range of the graph (the engine accepts more than is drawn). */
export const GRAPH = {
  fMin: 20,
  fMax: 20000,
  dbMin: -18,
  dbMax: 18,
  pad: { left: 40, right: 16, top: 24, bottom: 28 },
} as const

export interface Size {
  width: number
  height: number
}

export type Field = 'frequencyHz' | 'gainDb' | 'q'

const FIELD_RANGE: Record<Field, [number, number]> = {
  frequencyHz: [EQ_LIMITS.freqMin, EQ_LIMITS.freqMax],
  gainDb: [EQ_LIMITS.gainMin, EQ_LIMITS.gainMax],
  q: [EQ_LIMITS.qMin, EQ_LIMITS.qMax],
}

export function fieldRange(field: Field): [number, number] {
  return FIELD_RANGE[field]
}

function clampNumber(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value))
}

/** Clamp one field to the engine limit. Non-finite input is reported as unusable. */
export function clampField(
  field: Field,
  value: number,
): { value: number; clamped: boolean; valid: boolean } {
  if (!Number.isFinite(value)) return { value: NaN, clamped: false, valid: false }
  const [low, high] = FIELD_RANGE[field]
  const next = clampNumber(value, low, high)
  return { value: next, clamped: next !== value, valid: true }
}

/** Clamp a whole band so it always passes nf-eq validation. */
export function clampBand(band: ParametricBand): ParametricBand {
  return {
    ...band,
    frequencyHz: clampNumber(band.frequencyHz, EQ_LIMITS.freqMin, EQ_LIMITS.freqMax),
    gainDb: clampNumber(band.gainDb, EQ_LIMITS.gainMin, EQ_LIMITS.gainMax),
    q: clampNumber(band.q, EQ_LIMITS.qMin, EQ_LIMITS.qMax),
  }
}

export function plotRect(size: Size) {
  const { left, right, top, bottom } = GRAPH.pad
  return {
    left,
    top,
    width: Math.max(1, size.width - left - right),
    height: Math.max(1, size.height - top - bottom),
  }
}

const LOG_MIN = Math.log10(GRAPH.fMin)
const LOG_SPAN = Math.log10(GRAPH.fMax) - LOG_MIN

export function freqToX(hz: number, size: Size): number {
  const plot = plotRect(size)
  const f = clampNumber(hz, GRAPH.fMin, GRAPH.fMax)
  return plot.left + ((Math.log10(f) - LOG_MIN) / LOG_SPAN) * plot.width
}

export function xToFreq(x: number, size: Size): number {
  const plot = plotRect(size)
  const t = clampNumber((x - plot.left) / plot.width, 0, 1)
  return GRAPH.fMin * Math.pow(10, t * LOG_SPAN)
}

export function gainToY(db: number, size: Size): number {
  const plot = plotRect(size)
  const g = clampNumber(db, GRAPH.dbMin, GRAPH.dbMax)
  return plot.top + ((GRAPH.dbMax - g) / (GRAPH.dbMax - GRAPH.dbMin)) * plot.height
}

export function yToGain(y: number, size: Size): number {
  const plot = plotRect(size)
  const t = clampNumber((y - plot.top) / plot.height, 0, 1)
  return GRAPH.dbMax - t * (GRAPH.dbMax - GRAPH.dbMin)
}

/**
 * A frequency or gain dragged from `start` by a distance on the graph. A band
 * inside the graph stops at its edge; one outside moves from where it is.
 */
export function dragFrequency(start: number, dx: number, size: Size): number {
  if (dx === 0) return start
  const hz = start * Math.pow(10, (dx / plotRect(size).width) * LOG_SPAN)
  return roundFreq(clampNumber(hz, Math.min(start, GRAPH.fMin), Math.max(start, GRAPH.fMax)))
}

export function dragGain(start: number, dy: number, size: Size): number {
  if (dy === 0) return start
  const db = start - (dy / plotRect(size).height) * (GRAPH.dbMax - GRAPH.dbMin)
  return roundGain(clampNumber(db, Math.min(start, GRAPH.dbMin), Math.max(start, GRAPH.dbMax)))
}

function roundFreq(hz: number): number {
  return hz >= 100 ? Math.round(hz) : Math.round(hz * 10) / 10
}

function roundGain(db: number): number {
  return Math.round(db * 10) / 10
}

export function roundQ(q: number): number {
  return Math.round(q * 100) / 100
}

export const KIND_NAMES: Record<FilterKind, string> = {
  peaking: 'Peaking',
  lowShelf: 'Low shelf',
  highShelf: 'High shelf',
  lowPass: 'Low pass',
  highPass: 'High pass',
  notch: 'Notch',
  bandPass: 'Band pass',
  allPass: 'All pass',
}

export function kindUsesGain(kind: FilterKind): boolean {
  return kind === 'peaking' || kind === 'lowShelf' || kind === 'highShelf'
}

/** Keyboard steps. `fine` is the Shift modifier. All results are clamped. */
export function stepFrequency(hz: number, direction: 1 | -1, fine: boolean): number {
  const octave = fine ? 1 / 48 : 1 / 12
  return roundFreq(clampField('frequencyHz', hz * Math.pow(2, direction * octave)).value)
}

export function stepGain(db: number, direction: 1 | -1, fine: boolean): number {
  return roundGain(clampField('gainDb', db + direction * (fine ? 0.1 : 1)).value)
}

export function stepQ(q: number, direction: 1 | -1, fine: boolean): number {
  return roundQ(clampField('q', q * Math.pow(fine ? 1.02 : 1.1, direction)).value)
}

/** Q from a wheel delta: scrolling up (negative deltaY) raises Q. */
/** Clamped, unrounded Q after one wheel event; callers keep it so small trackpad deltas add up. */
export function qFromWheel(q: number, deltaY: number, pinch: boolean): number {
  const factor = Math.pow(2, -deltaY * (pinch ? 0.01 : 0.0025))
  return clampField('q', q * factor).value
}

export interface SelectionState {
  selected: number | null
}

export type SelectionAction =
  | { type: 'select'; index: number | null }
  | { type: 'added'; index: number }
  | { type: 'removed'; index: number; remaining: number }

export function selectionReducer(state: SelectionState, action: SelectionAction): SelectionState {
  switch (action.type) {
    case 'select':
      return { selected: action.index }
    case 'added':
      return { selected: action.index }
    case 'removed': {
      if (action.remaining <= 0) return { selected: null }
      if (state.selected === null) return state
      if (state.selected === action.index) {
        return { selected: Math.min(action.index, action.remaining - 1) }
      }
      return { selected: state.selected > action.index ? state.selected - 1 : state.selected }
    }
  }
}

export function canAddBand(count: number): boolean {
  return count < EQ_LIMITS.maxBands
}

/** Build the band for a double-click at a point on the graph. */
export function bandAtPoint(x: number, y: number, size: Size): ParametricBand {
  return clampBand({
    enabled: true,
    kind: 'peaking',
    frequencyHz: roundFreq(xToFreq(x, size)),
    gainDb: roundGain(yToGain(y, size)),
    q: 1,
    channel: 'both',
  })
}
