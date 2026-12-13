/**
 * The measure screen's tick: one light haptic when the live dot enters the
 * next ring (CALIBRATION_WORKFLOW §4). Positions guide only; the tick never
 * starts or weights a capture.
 */
import * as Haptics from 'expo-haptics';

export interface TickDot {
  xM: number;
  yM: number;
  tracking?: string;
}

export interface TickRing {
  xM: number;
  yM: number;
  radiusM: number;
  state: 'next' | 'todo' | 'done';
}

/** Whether a tracked dot sits inside one of the next rings. */
export function insideNextRing(dot: TickDot | null, rings: readonly TickRing[]): boolean {
  if (!dot || dot.tracking !== 'ok') return false;
  return rings.some(
    (ring) => ring.state === 'next' && Math.hypot(dot.xM - ring.xM, dot.yM - ring.yM) <= ring.radiusM,
  );
}

/**
 * Whether to tick now: on entering a ring, never while the phone records,
 * because the motor would be heard in the sweep.
 */
export function shouldTick(wasInside: boolean, inside: boolean, recording: boolean): boolean {
  return inside && !wasInside && !recording;
}

/** One light tick; a phone without haptics stays silent. */
export function tick(): void {
  Haptics.selectionAsync().catch(() => {});
}
