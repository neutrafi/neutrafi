/**
 * Auto capture for the measure step (plan C7). Live locating only guides the
 * mic: these helpers decide when a sweep starts and whether a finished one is
 * measured again because the mic moved, never which captures are averaged or
 * how they are weighted (positioning rule R1, R2, R4).
 */
import type { CaptureProblem, CaptureSummary, SurveyPoint } from '@/lib/survey'
import type { TrackingState } from '@/lib/trackingApi'

/** Ring radius the boards draw around each spot, in metres. */
export const RING_RADIUS_M = 0.08
/** A sweep the mic moved across by more than this is measured again (C4 stillness spread). */
export const MOVED_LIMIT_M = 0.02
/** Below this bass SNR (30–300 Hz) a take counts as noisy (W9). */
export const BASS_SNR_MIN_DB = 20

export interface Point2 {
  x: number
  y: number
}

export type AutoCapture = 'idle' | 'holdStill' | 'capture'

/** Where the seat was measured, in the grille-pair frame (metres). */
export interface SeatAnchor {
  xM: number
  yM: number
}

/**
 * Ring centres in the grille-pair frame: the seat anchor plus each spot's
 * layout offset from the seat, unscaled (the offsets are real distances, so
 * "40 cm left" is 0.4 m). Null before the seat is anchored; the map then
 * draws the rings at their layout positions.
 */
export function ringCentres(
  points: SurveyPoint[],
  seatAnchor: SeatAnchor | null,
): Array<{ id: string; xM: number; yM: number }> | null {
  const seat = points[0]
  if (!seat || !seatAnchor) return null
  return points.map((point) => ({
    id: point.id,
    xM: seatAnchor.xM + point.x - seat.x,
    yM: seatAnchor.yM + point.y - seat.y,
  }))
}

export interface AutoCaptureInput {
  /** Live locating, the dot in the grille-pair frame; null without locating. */
  tracking: {
    running: boolean
    dot: (Point2 & { tracking: TrackingState }) | null
    still: boolean
  } | null
  /**
   * The next ring in the same frame. An infinite radius gates nothing: the
   * seat is wherever the listener sits.
   */
  nextRing: (Point2 & { radiusM: number }) | null
  /** A sweep runs, or the screen waits for an answer. */
  busy: boolean
}

/** Capture once the dot holds still inside the next ring. */
export function autoCaptureDecision({ tracking, nextRing, busy }: AutoCaptureInput): AutoCapture {
  const dot = tracking?.dot
  if (busy || !tracking?.running || !dot || dot.tracking !== 'ok' || !nextRing) return 'idle'
  if (Math.hypot(dot.x - nextRing.x, dot.y - nextRing.y) > nextRing.radiusM) return 'idle'
  return tracking.still ? 'capture' : 'holdStill'
}

/**
 * Lets one capture through per spot and stay in the ring. `fired` is the
 * spot already triggered; it clears once the dot leaves the ring or stops
 * holding still, so a failed sweep does not restart by itself.
 */
export function nextTrigger(
  fired: string | null,
  decision: AutoCapture,
  pointId: string | null,
  busy: boolean,
): { fire: boolean; fired: string | null } {
  if (decision === 'capture' && pointId !== null && fired !== pointId) {
    return { fire: true, fired: pointId }
  }
  if (decision !== 'capture' && !busy) return { fire: false, fired: null }
  return { fire: false, fired }
}

/**
 * How far the mic moved across the newest sweep: the move reported after it,
 * or null while no new report has arrived (`before` is the value when the
 * sweep started).
 */
export function sweepMove(before: number | null, now: number | null): number | null {
  return now !== null && now !== before ? now : null
}

/** Why a finished capture should be measured again, or null when it is clean. */
export function captureProblem(
  summary: CaptureSummary | null,
  movedM: number | null,
): CaptureProblem | null {
  if (!summary || summary.cancelled) return null
  if (!summary.accepted) {
    if (summary.code === 'measure.clipped') return 'clipped'
    if (summary.code === 'measure.too_quiet') return 'noisy'
    return null
  }
  if (movedM !== null && movedM > MOVED_LIMIT_M) return 'moved'
  if (summary.clipped) return 'clipped'
  if (summary.tooQuiet) return 'noisy'
  if (summary.bandSnr && summary.bandSnr.lowDb < BASS_SNR_MIN_DB) return 'noisy'
  return null
}

/**
 * Maps the live dot (grille frame: left speaker at 0,0, right at spacing,0,
 * y toward the listener) onto the room map. Before the seat is measured the
 * grille is scaled onto the map's speakers; once it is, `anchor` pins the dot
 * at the seat capture to the seat spot so the rings keep their true spacing.
 */
export function liveFrame(
  spacingM: number,
  speakers: { left: Point2; right: Point2 },
  anchor: { live: Point2; map: Point2 } | null,
): { toMap: (dot: Point2) => Point2; scale: number } {
  if (anchor) {
    return {
      toMap: (dot) => ({
        x: anchor.map.x + dot.x - anchor.live.x,
        y: anchor.map.y + dot.y - anchor.live.y,
      }),
      scale: 1,
    }
  }
  const scale = spacingM > 0 ? (speakers.right.x - speakers.left.x) / spacingM : 1
  return {
    toMap: (dot) => ({ x: speakers.left.x + dot.x * scale, y: speakers.left.y + dot.y * scale }),
    scale,
  }
}
