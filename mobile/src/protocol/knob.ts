/**
 * Master-volume knob math.
 *
 * The knob is a 270° control: 0 % at 135° (lower left) to 100 % at 405°
 * (lower right). A drag maps 200 points of vertical travel to the full range.
 * All values are linear in the desktop master control, not dB.
 */

export const MIN_VOLUME = 0
export const MAX_VOLUME = 100
export const KNOB_START_DEG = 135
const KNOB_SWEEP_DEG = 270
export const KNOB_END_DEG = KNOB_START_DEG + KNOB_SWEEP_DEG
const DRAG_PIXELS_FOR_FULL_RANGE = 200

export function clampVolume(value: number): number {
  if (!Number.isFinite(value)) return MIN_VOLUME
  return Math.min(MAX_VOLUME, Math.max(MIN_VOLUME, value))
}

export function quantizeVolume(value: number, step = 1): number {
  if (!Number.isFinite(value) || step <= 0) return MIN_VOLUME
  return clampVolume(Math.round(value / step) * step)
}

/** 0–100 → 135–405 degrees for the SVG arc. */
export function volumeToAngle(volume: number): number {
  return KNOB_START_DEG + (clampVolume(volume) / MAX_VOLUME) * KNOB_SWEEP_DEG
}

/**
 * 135–405 degrees → 0–100. Angles are normalised to one turn; the 90° dead
 * zone between 45° and 135° clamps to the nearer end.
 */
export function angleToVolume(angle: number): number {
  if (!Number.isFinite(angle)) return MIN_VOLUME
  let normalized = angle % 360
  if (normalized < 0) normalized += 360
  if (normalized > 45 && normalized < KNOB_START_DEG) {
    return normalized <= 90 ? MAX_VOLUME : MIN_VOLUME
  }
  const wrapped = normalized < KNOB_START_DEG ? normalized + 360 : normalized
  return clampVolume(((wrapped - KNOB_START_DEG) / KNOB_SWEEP_DEG) * MAX_VOLUME)
}

/**
 * Vertical drag: up increases, down decreases. `startVolume` is captured on
 * grant; `dy` is the pan gesture's cumulative vertical movement.
 */
export function applyKnobDrag(
  startVolume: number,
  dy: number,
  pixelsForFullRange = DRAG_PIXELS_FOR_FULL_RANGE,
): number {
  if (!Number.isFinite(dy)) return clampVolume(startVolume)
  const travel = pixelsForFullRange > 0 ? pixelsForFullRange : DRAG_PIXELS_FOR_FULL_RANGE
  return clampVolume(startVolume - (dy / travel) * MAX_VOLUME)
}

/** Time between two volumes of one drag: the desktop takes 20 commands a second (§11.2). */
const DRAG_SEND_MS = 60

/**
 * Pass on the volumes of one drag no faster than the desktop takes them. The
 * first goes out at once, and the last one always does.
 */
export function pacedDrag(send: (volume: number) => void): (volume: number) => void {
  let sent: number | null = null
  let newest = 0
  let waiting = false
  const next = () => {
    if (newest === sent) return
    sent = newest
    waiting = true
    send(newest)
    setTimeout(() => {
      waiting = false
      next()
    }, DRAG_SEND_MS)
  }
  return (volume) => {
    newest = volume
    if (!waiting) next()
  }
}

export function stepVolume(value: number, delta: number): number {
  return quantizeVolume(clampVolume(value) + delta, 1)
}

export function formatVolume(value: number): string {
  return String(Math.round(clampVolume(value)))
}
