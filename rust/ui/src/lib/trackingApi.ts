/**
 * Live tracking (phone locating) bridge for the Calibrate UI.
 *
 * In the Tauri desktop shell the functions wrap the `room_tracking_*`
 * commands in `remote_commands.rs` and the `room://tracking` events emitted
 * by `live_tracking.rs`; in a plain browser they resolve without effect so
 * the wizard stays usable. Positions only guide the user: nothing here
 * weights or selects captures.
 */
import { call, subscribe } from './api'

/** Tracking state of the live dot, matching `nf_remote_proto::Tracking`. */
export type TrackingState = 'ok' | 'searching' | 'lost'

/** The live dot on the floor plan. */
interface TrackingDot {
  xM: number
  yM: number
  /** 1-sigma radius in metres. */
  uncertaintyM: number
  tracking: TrackingState
}

/** One click period of live locating. */
export interface TrackingPosition {
  /** Range to each speaker (0 left, 1 right), when its click was heard. */
  rangesM: [number | null, number | null]
  /** The smoothed live dot, once there is one. */
  dot: TrackingDot | null
  /** The mic has held still for about a second (timing only). */
  still: boolean
}

/** What one tracking session reports to the desktop UI. */
export type TrackingNotice =
  | { kind: 'held'; speaker: number }
  | { kind: 'grille'; spacingM: number; swapped: boolean }
  | { kind: 'grilleFailed' }
  | ({ kind: 'position' } & TrackingPosition)
  | { kind: 'ended'; reason: string }
  /**
   * Clicks resumed after a measurement sweep. `movedM` is how far the dot
   * moved across the sweep (null without a fix on both sides); a capture
   * that moved more than 2 cm is measured again.
   */
  | { kind: 'resumed'; movedM: number | null }

/** Where the clicks play: on the output of the survey, no louder than the checked level. */
export interface ClickOutput {
  outputUid: string
  /** First output channel of the speaker pair. */
  outputPair: number
  levelDbfs: number
}

/** A wired mic on this computer that streams for live locating. */
export interface WiredMic {
  inputUid: string
  inputChannel: number
  sampleRate: number
}

/**
 * Start live locating for the active phone survey: play the click train on
 * the survey's two speakers and ask the phone to stream its mic. With `wired`
 * it starts locating with that wired mic on this computer instead. Heights are
 * in metres; without them the desktop defaults (1.0 / 1.1 m) are used.
 */
export async function trackingStart(
  output: ClickOutput,
  swapped = false,
  wired: WiredMic | null = null,
  speakerHeightM?: number,
  earHeightM?: number,
): Promise<void> {
  if (wired) {
    await call('room_tracking_start_wired', {
      request: {
        ...wired,
        ...output,
        speakerHeightM: speakerHeightM ?? null,
        earHeightM: earHeightM ?? null,
        swapped,
      },
    })
    return
  }
  await call('room_tracking_start', {
    ...output,
    speakerHeightM: speakerHeightM ?? null,
    earHeightM: earHeightM ?? null,
    swapped,
  })
}

/** Record a hold at a speaker's grille: 0 left, 1 right. */
export async function trackingHold(speaker: 0 | 1): Promise<void> {
  await call('room_tracking_hold', { speaker })
}

/** Stop live locating: the clicks, the mic stream and the phone's dot. */
export async function trackingStop(): Promise<void> {
  await call('room_tracking_stop')
}

/**
 * Subscribe to the `room://tracking` notices. Returns an unsubscribe
 * function; in browser mode the callback never fires.
 */
export async function onTracking(cb: (notice: TrackingNotice) => void): Promise<() => void> {
  return subscribe<TrackingNotice>('room://tracking', cb)
}
