import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import type { CorrectionSnapshot } from '../types'
import * as api from '../lib/api'

export interface CorrectionContextValue {
  enabled: boolean
  bypassed: boolean
  latched: boolean
  /** Whether the user's EQ is in the sound: Neutrafi on, and no bypass that takes it out. */
  eqHeard: boolean
  /** What is in the sound now, for the status text; empty while the desktop has not said it. */
  plays: string
  /** Live whole-chain headroom (<= 0 dB), or null before the first snapshot. */
  headroomDb: number | null
  /** Last command or load error, shown beside the switch. */
  error: string | null
  /** Resolves once the backend has the new state, or to false when it refused it. */
  setEnabled: (enabled: boolean) => Promise<boolean>
  beginBypass: () => void
  endBypass: () => void
  releaseBypass: () => void
  latchBypass: () => void
  /** Whether a bypass takes out the correction only. Changing it ends a held one. */
  setKeepEq: (keepEq: boolean) => void
}

const CorrectionContext = createContext<CorrectionContextValue | null>(null)

const LATCH_MS = 600

interface BypassState {
  bypassed: boolean
  latched: boolean
}

type BypassAction =
  { type: 'begin' | 'latch' } | { type: 'end' | 'release' } | { type: 'sync'; bypassed: boolean }

const INITIAL_BYPASS: BypassState = { bypassed: false, latched: false }

function bypassReducer(state: BypassState, action: BypassAction): BypassState {
  switch (action.type) {
    case 'begin':
      return { ...state, bypassed: true }
    case 'end':
      return state.latched ? state : { ...state, bypassed: false }
    case 'release':
      return { bypassed: false, latched: false }
    case 'latch':
      return { bypassed: true, latched: true }
    case 'sync':
      // Held somewhere else (popover, phone): it stays until someone ends it.
      return { bypassed: action.bypassed, latched: action.bypassed }
    default:
      return state
  }
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName.toLowerCase()
  if (tag === 'input' || tag === 'textarea' || tag === 'select' || tag === 'option') return true
  if (target.closest('button, a, [role="slider"], [role="tab"], [role="switch"]')) return true
  return false
}

/** Targets where the B key stays a normal key (typing, sliders, tabs, switches). */
function isTextTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName.toLowerCase()
  if (tag === 'input' || tag === 'textarea' || tag === 'select') return true
  return Boolean(target.closest('[role="slider"], [role="tab"], [role="switch"]'))
}

/**
 * The main switch is persistent; bypass is a temporary listening state that latches
 * after a 600 ms hold. A bypass NEVER turns Neutrafi off.
 *
 * `onBypassChange` publishes the hold-to-bypass state. A bypass takes out the
 * correction and the user's EQ, or with `keepEq` the correction only. The EQ
 * settings never change.
 */
export function CorrectionProvider({
  enabled,
  bypassed: bypassedProp = false,
  eqHeard = enabled,
  plays = '',
  headroomDb = null,
  error = null,
  onEnabledChange,
  onBypassChange,
  children,
}: {
  enabled: boolean
  bypassed?: boolean
  eqHeard?: boolean
  plays?: string
  headroomDb?: number | null
  error?: string | null
  /** May answer false, or a promise of it, when the change did not work. */
  onEnabledChange: (enabled: boolean) => unknown
  onBypassChange?: (bypassed: boolean, keepEq: boolean) => void
  children: ReactNode
}) {
  const [bypassState, dispatch] = useReducer(bypassReducer, INITIAL_BYPASS)
  const latchedRef = useRef(false)
  const holdingRef = useRef(false)
  const timerRef = useRef<number | null>(null)
  const keepEqRef = useRef(false)

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current)
      timerRef.current = null
    }
  }, [])

  const publishBypass = useCallback(
    (bypassed: boolean) => {
      onBypassChange?.(bypassed, keepEqRef.current)
    },
    [onBypassChange],
  )

  const releaseBypass = useCallback(() => {
    clearTimer()
    holdingRef.current = false
    latchedRef.current = false
    dispatch({ type: 'release' })
    publishBypass(false)
  }, [clearTimer, publishBypass])

  const beginBypass = useCallback(() => {
    if (!enabled) return
    if (latchedRef.current) {
      releaseBypass()
      return
    }
    holdingRef.current = true
    dispatch({ type: 'begin' })
    publishBypass(true)
    clearTimer()
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null
      if (!holdingRef.current) return
      latchedRef.current = true
      dispatch({ type: 'latch' })
      publishBypass(true)
    }, LATCH_MS)
  }, [clearTimer, enabled, publishBypass, releaseBypass])

  const endBypass = useCallback(() => {
    if (!holdingRef.current) return
    holdingRef.current = false
    clearTimer()
    if (latchedRef.current) return
    dispatch({ type: 'end' })
    publishBypass(false)
  }, [clearTimer, publishBypass])

  const latchBypass = useCallback(() => {
    if (!enabled) return
    clearTimer()
    holdingRef.current = false
    latchedRef.current = true
    dispatch({ type: 'latch' })
    publishBypass(true)
  }, [clearTimer, enabled, publishBypass])

  const setKeepEq = useCallback(
    (keepEq: boolean) => {
      keepEqRef.current = keepEq
      releaseBypass()
    },
    [releaseBypass],
  )

  const setEnabled = useCallback(
    async (next: boolean) => {
      if (!next) releaseBypass()
      return (await onEnabledChange(next)) !== false
    },
    [onEnabledChange, releaseBypass],
  )

  // Keep the local hold state in sync with the authoritative backend state
  // when the stage is changed elsewhere (profile switch, remote, tests).
  useEffect(() => {
    if (holdingRef.current) return
    if (!bypassedProp) {
      latchedRef.current = false
      dispatch({ type: 'release' })
    } else {
      latchedRef.current = true
      dispatch({ type: 'sync', bypassed: true })
    }
  }, [bypassedProp])

  useEffect(() => {
    if (enabled) return
    holdingRef.current = false
    latchedRef.current = false
    clearTimer()
    dispatch({ type: 'release' })
    publishBypass(false)
  }, [enabled, clearTimer, publishBypass])

  useEffect(() => () => clearTimer(), [clearTimer])

  useEffect(() => {
    // Space and B both hold-to-bypass: tap = momentary, hold > 600 ms latches.
    // Capture phase so focused controls cannot swallow the key first.
    const isSpace = (event: KeyboardEvent) => event.code === 'Space'
    const isB = (event: KeyboardEvent) => event.key === 'b' || event.key === 'B'
    const blocked = (event: KeyboardEvent) => event.metaKey || event.ctrlKey || event.altKey
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat || blocked(event)) return
      if (isSpace(event)) {
        if (isEditableTarget(event.target)) return
      } else if (isB(event)) {
        if (isTextTarget(event.target)) return
      } else return
      event.preventDefault()
      beginBypass()
    }
    const onKeyUp = (event: KeyboardEvent) => {
      if (blocked(event)) return
      if (isSpace(event)) {
        if (isEditableTarget(event.target)) return
      } else if (isB(event)) {
        if (isTextTarget(event.target)) return
      } else return
      event.preventDefault()
      endBypass()
    }
    window.addEventListener('keydown', onKeyDown, true)
    window.addEventListener('keyup', onKeyUp, true)
    return () => {
      window.removeEventListener('keydown', onKeyDown, true)
      window.removeEventListener('keyup', onKeyUp, true)
    }
  }, [beginBypass, endBypass])

  const bypassed = enabled && bypassState.bypassed
  const latched = enabled && bypassState.latched

  const value = useMemo<CorrectionContextValue>(
    () => ({
      enabled,
      bypassed,
      latched,
      eqHeard,
      plays,
      headroomDb,
      error,
      setEnabled,
      beginBypass,
      endBypass,
      releaseBypass,
      latchBypass,
      setKeepEq,
    }),
    [
      enabled,
      bypassed,
      latched,
      eqHeard,
      plays,
      headroomDb,
      error,
      setEnabled,
      beginBypass,
      endBypass,
      releaseBypass,
      latchBypass,
      setKeepEq,
    ],
  )

  return <CorrectionContext.Provider value={value}>{children}</CorrectionContext.Provider>
}

export function useCorrection(): CorrectionContextValue {
  const value = useContext(CorrectionContext)
  if (!value) throw new Error('useCorrection must be used inside CorrectionProvider')
  return value
}

/**
 * For screens that judge the correction alone: while mounted, the bypass
 * button and the B key take out the correction and leave the EQ on.
 */
export function useCorrectionOnlyBypass(): void {
  const { setKeepEq } = useCorrection()
  useEffect(() => {
    setKeepEq(true)
    return () => setKeepEq(false)
  }, [setKeepEq])
}

/**
 * Backend controller for the dedicated Correction stage.
 *
 * It is deliberately separate from `useEq`: the main switch and the
 * bypass silence the user's EQ in the chain, but never change its settings.
 */
export function useCorrectionStage() {
  const [snapshot, setSnapshot] = useState<CorrectionSnapshot | null>(null)
  const [error, setError] = useState<string | null>(null)
  const snapshotRef = useRef<CorrectionSnapshot | null>(null)
  const generation = useRef(0)

  const adopt = useCallback((next: CorrectionSnapshot) => {
    snapshotRef.current = next
    setSnapshot(next)
    setError(null)
  }, [])

  const load = useCallback(async () => {
    const request = generation.current
    try {
      const next = await api.getCorrection()
      if (request === generation.current) adopt(next)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    }
  }, [adopt])

  useEffect(() => {
    const request = generation.current
    api.getCorrection().then(
      (next) => {
        if (request === generation.current) adopt(next)
      },
      (cause: unknown) => setError(cause instanceof Error ? cause.message : String(cause)),
    )
  }, [adopt])

  // The desktop emits this event whenever the live Correction stage changes,
  // whether the change came from this window, the paired phone or the DAW
  // plugin endpoint. Refetch rather than trusting the payload so every source
  // converges on the same snapshot shape.
  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    void (async () => {
      try {
        const off = await api.subscribe('correction://changed', () => {
          generation.current += 1
          void load()
        })
        if (disposed) off()
        else unlisten = off
      } catch {
        // Browser preview and the mock backend have no Tauri event bridge.
      }
    })()
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [load])

  /** Show a change before the desktop confirms it. What an audible EQ adds, only Rust can name. */
  const assume = useCallback(
    (next: CorrectionSnapshot) => adopt({ ...next, plays: next.eqHeard ? '' : 'Original sound' }),
    [adopt],
  )

  /** Go back to the state the backend really has, then say why: a fresh state clears the error. */
  const fail = useCallback(
    async (cause: unknown) => {
      await load()
      setError(cause instanceof Error ? cause.message : String(cause))
    },
    [load],
  )

  /** Resolves to whether the backend has the new state. */
  const setEnabled = useCallback(
    async (enabled: boolean): Promise<boolean> => {
      const current = snapshotRef.current
      if (!current) return false
      const request = ++generation.current
      assume({
        ...current,
        settings: { ...current.settings, enabled },
        bypassed: enabled && current.bypassed,
        eqHeard: enabled && (current.eqHeard || !current.bypassed),
      })
      try {
        const next = await api.neutrafiSetEnabled(enabled)
        if (request === generation.current) adopt(next)
        return true
      } catch (cause) {
        void fail(cause)
        return false
      }
    },
    [adopt, assume, fail],
  )

  const setBypass = useCallback(
    async (bypassed: boolean, keepEq = false) => {
      const current = snapshotRef.current
      if (!current) return
      const request = ++generation.current
      const eqHeard = current.settings.enabled && (!bypassed || keepEq)
      assume({ ...current, bypassed, eqHeard })
      try {
        const next = await api.correctionSetBypass(bypassed, keepEq)
        if (request === generation.current) adopt(next)
      } catch (cause) {
        void fail(cause)
      }
    },
    [adopt, assume, fail],
  )

  return { snapshot, error, setEnabled, setBypass, refresh: load }
}

/**
 * The Correction stage as it would play on an output that does not play now.
 * Null while the window follows the playing output, or before it is read.
 */
export function useViewedCorrection(viewed: string | null, profilesRevision: number) {
  const [snapshot, setSnapshot] = useState<CorrectionSnapshot | null>(null)
  useEffect(() => {
    if (viewed === null) return
    let cancelled = false
    let unlisten: (() => void) | undefined
    const load = () =>
      api.getCorrection(viewed).then(
        (next) => {
          if (!cancelled) setSnapshot(next)
        },
        () => {
          // The page then shows the EQ alone; the playing output reports the error.
        },
      )
    void load()
    api
      .subscribe('correction://changed', () => void load())
      .then(
        (off) => {
          if (cancelled) off()
          else unlisten = off
        },
        () => {
          // Tests without an event bridge read it once.
        },
      )
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [viewed, profilesRevision])
  return snapshot?.output === viewed ? snapshot : null
}
