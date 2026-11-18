import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  type ReactNode,
} from 'react'

export interface CorrectionContextValue {
  enabled: boolean
  bypassed: boolean
  latched: boolean
  setEnabled: (enabled: boolean) => void
  beginBypass: () => void
  endBypass: () => void
  releaseBypass: () => void
  latchBypass: () => void
}

const CorrectionContext = createContext<CorrectionContextValue | null>(null)

const LATCH_MS = 600

interface BypassState {
  enabled: boolean
  bypassed: boolean
  latched: boolean
}

type BypassAction = { type: 'begin' | 'end' | 'release' | 'latch'; enabled: boolean }

const INITIAL_BYPASS: BypassState = { enabled: true, bypassed: false, latched: false }

function bypassReducer(state: BypassState, action: BypassAction): BypassState {
  const base: BypassState =
    state.enabled === action.enabled
      ? state
      : { enabled: action.enabled, bypassed: false, latched: false }
  switch (action.type) {
    case 'begin':
      return { ...base, enabled: action.enabled, bypassed: true }
    case 'end':
      return base.latched ? base : { ...base, enabled: action.enabled, bypassed: false }
    case 'release':
      return { ...base, enabled: action.enabled, bypassed: false, latched: false }
    case 'latch':
      return { ...base, enabled: action.enabled, bypassed: true, latched: true }
    default:
      return base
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

/**
 * Correction is persistent; bypass is a temporary listening state that latches
 * after a 600 ms hold. A bypass NEVER turns Correction off (DECISIONS.md #4 and
 * interface spec §0.5).
 */
export function CorrectionProvider({
  enabled,
  onEnabledChange,
  children,
}: {
  enabled: boolean
  onEnabledChange: (enabled: boolean) => void
  children: ReactNode
}) {
  const [bypassState, dispatch] = useReducer(bypassReducer, {
    ...INITIAL_BYPASS,
    enabled,
  })
  const latchedRef = useRef(false)
  const holdingRef = useRef(false)
  const timerRef = useRef<number | null>(null)

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current)
      timerRef.current = null
    }
  }, [])

  const releaseBypass = useCallback(() => {
    clearTimer()
    holdingRef.current = false
    latchedRef.current = false
    dispatch({ type: 'release', enabled })
  }, [clearTimer, enabled])

  const beginBypass = useCallback(() => {
    if (!enabled) return
    if (latchedRef.current) {
      releaseBypass()
      return
    }
    holdingRef.current = true
    dispatch({ type: 'begin', enabled })
    clearTimer()
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null
      if (!holdingRef.current) return
      latchedRef.current = true
      dispatch({ type: 'latch', enabled })
    }, LATCH_MS)
  }, [clearTimer, enabled, releaseBypass])

  const endBypass = useCallback(() => {
    if (!holdingRef.current) return
    holdingRef.current = false
    clearTimer()
    if (latchedRef.current) return
    dispatch({ type: 'end', enabled })
  }, [clearTimer, enabled])

  const latchBypass = useCallback(() => {
    if (!enabled) return
    clearTimer()
    holdingRef.current = false
    latchedRef.current = true
    dispatch({ type: 'latch', enabled })
  }, [clearTimer, enabled])

  const setEnabled = useCallback(
    (next: boolean) => {
      if (!next) releaseBypass()
      onEnabledChange(next)
    },
    [onEnabledChange, releaseBypass],
  )

  useEffect(() => {
    if (enabled) return
    holdingRef.current = false
    latchedRef.current = false
    clearTimer()
    dispatch({ type: 'release', enabled })
  }, [enabled, clearTimer])

  useEffect(() => () => clearTimer(), [clearTimer])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.code !== 'Space' || event.repeat) return
      if (event.metaKey || event.ctrlKey || event.altKey) return
      if (isEditableTarget(event.target)) return
      event.preventDefault()
      beginBypass()
    }
    const onKeyUp = (event: KeyboardEvent) => {
      if (event.code !== 'Space') return
      if (event.metaKey || event.ctrlKey || event.altKey) return
      if (isEditableTarget(event.target)) return
      event.preventDefault()
      endBypass()
    }
    window.addEventListener('keydown', onKeyDown)
    window.addEventListener('keyup', onKeyUp)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('keyup', onKeyUp)
    }
  }, [beginBypass, endBypass])

  const bypassed = enabled && bypassState.enabled === enabled && bypassState.bypassed
  const latched = enabled && bypassState.enabled === enabled && bypassState.latched

  const value = useMemo<CorrectionContextValue>(
    () => ({
      enabled,
      bypassed,
      latched,
      setEnabled,
      beginBypass,
      endBypass,
      releaseBypass,
      latchBypass,
    }),
    [enabled, bypassed, latched, setEnabled, beginBypass, endBypass, releaseBypass, latchBypass],
  )

  return <CorrectionContext.Provider value={value}>{children}</CorrectionContext.Provider>
}

export function useCorrection(): CorrectionContextValue {
  const value = useContext(CorrectionContext)
  if (!value) throw new Error('useCorrection must be used inside CorrectionProvider')
  return value
}
