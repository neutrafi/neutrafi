/**
 * Progress for a phone recording: the desktop emits
 * `remote-survey:sweep-started` when the sweep for a requested capture starts,
 * with the expected length. Browser mode never emits it.
 */
import { listen } from '@tauri-apps/api/event'
import { isTauri } from './api'

export interface SweepStarted {
  type: 'sweepStarted'
  surveyId: string
  pointId: string
  durationMs: number
}

/** Progress stops short of done: the upload still follows the sweep. */
export const SWEEP_PROGRESS_CAP = 0.95

/** Fraction 0..SWEEP_PROGRESS_CAP of a sweep that started at `startedAt` (ms). */
export function sweepProgress(startedAt: number, durationMs: number, now: number): number {
  if (!(durationMs > 0)) return 0
  return Math.min(SWEEP_PROGRESS_CAP, Math.max(0, (now - startedAt) / durationMs))
}

/**
 * Report progress for `pointId`'s recording until the returned stop function
 * runs. Ticks every 100 ms after the sweep starts.
 */
export async function followPhoneSweep(
  pointId: string,
  onProgress: (progress: number) => void,
  subscribe: (cb: (event: SweepStarted) => void) => Promise<() => void> = onSweepStarted,
): Promise<() => void> {
  let timer: ReturnType<typeof setInterval> | null = null
  const unlisten = await subscribe((event) => {
    if (event.pointId !== pointId) return
    if (timer !== null) clearInterval(timer)
    const startedAt = Date.now()
    onProgress(0)
    timer = setInterval(
      () => onProgress(sweepProgress(startedAt, event.durationMs, Date.now())),
      100,
    )
  })
  return () => {
    if (timer !== null) clearInterval(timer)
    timer = null
    unlisten()
  }
}

/** Subscribe to the desktop's sweep-started events; never fires in a browser. */
export async function onSweepStarted(cb: (event: SweepStarted) => void): Promise<() => void> {
  if (!isTauri) return () => undefined
  return listen<SweepStarted>('remote-survey:sweep-started', (event) => cb(event.payload))
}
