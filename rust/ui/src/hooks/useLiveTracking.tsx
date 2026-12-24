import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import {
  onTracking,
  trackingHold,
  trackingStart,
  trackingStop,
  type TrackingNotice,
  type TrackingPosition,
  type ClickOutput,
  type WiredMic,
} from '@/lib/trackingApi'

/** What the survey screens know about live locating (positions guide only). */
export interface LiveTracking {
  /** Locating runs: the phone streams its mic and the clicks play. */
  running: boolean
  /** A start was asked for and has neither succeeded nor failed yet. */
  starting: boolean
  /** Grille holds recorded, 0 left and 1 right. */
  held: [boolean, boolean]
  /** Grille result once both holds are in. */
  grille: { spacingM: number; swapped: boolean } | null
  /** The mic was not heard at a speaker in time; `held` says which ones were found. */
  grilleFailed: boolean
  /** Newest live position, after the grille. */
  position: TrackingPosition | null
  /** How far the mic moved across the newest sweep, once clicks resumed. */
  lastMoveM: number | null
  /** Why locating stopped, when it did. */
  ended: string | null
  error: string | null
  /** Record a hold at one speaker's grille. */
  hold: (speaker: 0 | 1) => void
  /** Stop and start again from the grille. Resolves to whether locating runs again. */
  restart: () => Promise<boolean>
}

type TrackingState = Omit<LiveTracking, 'hold' | 'restart' | 'starting'>

const IDLE: TrackingState = {
  running: false,
  held: [false, false],
  grille: null,
  grilleFailed: false,
  position: null,
  lastMoveM: null,
  ended: null,
  error: null,
}

const message = (error: unknown) => (error instanceof Error ? error.message : String(error))

/** Fold one desktop notice into the screen state. */
export function applyTrackingNotice(state: TrackingState, notice: TrackingNotice): TrackingState {
  switch (notice.kind) {
    case 'held': {
      const held: [boolean, boolean] = [...state.held]
      if (notice.speaker === 0 || notice.speaker === 1) held[notice.speaker] = true
      return { ...state, held }
    }
    case 'grille':
      return {
        ...state,
        grille: { spacingM: notice.spacingM, swapped: notice.swapped },
        grilleFailed: false,
      }
    case 'grilleFailed':
      return { ...state, grille: null, grilleFailed: true }
    case 'position': {
      return {
        ...state,
        position: { rangesM: notice.rangesM, dot: notice.dot, still: notice.still },
      }
    }
    case 'ended':
      return { ...state, running: false, ended: notice.reason }
    case 'resumed':
      return { ...state, lastMoveM: notice.movedM }
  }
}

/**
 * Live locating for a survey, kept while `active` is true. It starts the
 * clicks and the mic stream, and stops them when `active` turns false or
 * the survey screen closes. `wired` streams a wired mic on this computer instead
 * of the phone's. `swapped` plays the left clicks on the right output
 * channel and back, after the person swaps the channels. Another output starts
 * locating again. A new level does not: each check and sweep passes its own on.
 */
export function useLiveTrackingSession(
  active: boolean,
  output: ClickOutput,
  swapped = false,
  wired: WiredMic | null = null,
): LiveTracking {
  const [state, setState] = useState(IDLE)
  const [generation, setGeneration] = useState(0)
  const restarted = useRef<(running: boolean) => void>(() => {})
  // A string key, so a new object with the same mic does not restart locating.
  const wiredKey = wired ? `${wired.inputUid}|${wired.inputChannel}|${wired.sampleRate}` : ''
  const latest = useRef({ output, wired })
  useEffect(() => {
    latest.current = { output, wired }
  })

  useEffect(() => {
    if (!active) {
      restarted.current(false)
      return
    }
    let cancelled = false
    let unlisten: (() => void) | null = null
    void (async () => {
      try {
        unlisten = await onTracking((notice) => {
          if (!cancelled) setState((current) => applyTrackingNotice(current, notice))
        })
        if (cancelled) return
        await trackingStart(latest.current.output, swapped, latest.current.wired)
        // A start after a reconnect reports the kept grille before it returns.
        if (cancelled) return
        setState((current) => ({ ...current, running: true }))
        restarted.current(true)
      } catch (error) {
        if (cancelled) return
        setState({ ...IDLE, error: message(error) })
        restarted.current(false)
      }
    })()
    return () => {
      cancelled = true
      unlisten?.()
      setState(IDLE)
      void trackingStop().catch(() => {})
    }
  }, [active, generation, output.outputUid, output.outputPair, swapped, wiredKey])

  const hold = useCallback((speaker: 0 | 1) => {
    void trackingHold(speaker).catch((error: unknown) =>
      setState((current) => ({ ...current, error: message(error) })),
    )
  }, [])
  const restart = useCallback(
    () =>
      new Promise<boolean>((resolve) => {
        restarted.current(false)
        restarted.current = resolve
        setGeneration((value) => value + 1)
      }),
    [],
  )

  const starting = active && !state.running && state.error === null && state.ended === null
  return { ...state, starting, hold, restart }
}

const LiveTrackingContext = createContext<LiveTracking | null>(null)

export function LiveTrackingProvider({
  value,
  children,
}: {
  value: LiveTracking
  children: ReactNode
}) {
  return <LiveTrackingContext.Provider value={value}>{children}</LiveTrackingContext.Provider>
}

/** Live locating for the open survey, or null outside one (e.g. in tests). */
export function useLiveTracking(): LiveTracking | null {
  return useContext(LiveTrackingContext)
}
