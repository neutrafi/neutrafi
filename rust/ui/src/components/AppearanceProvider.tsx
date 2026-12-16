import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import {
  applyAppearance,
  DEFAULT_APPEARANCE,
  loadAppearance,
  normalizeHex,
  resolveMode,
  saveAppearance,
  STORAGE_KEY,
  type AppearanceSettings,
  type Density,
  type ResolvedTheme,
  type ThemePreference,
} from '@/lib/theme'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import {
  DEFAULT_WINDOW_CONFIG,
  type TitleBarValue,
  type WindowButtonsValue,
  type WindowConfig,
} from '@/lib/configTypes'

export interface AppearanceSaveError {
  field: string
  message: string
}

interface AppearanceContextValue extends AppearanceSettings {
  mode: ResolvedTheme
  saveError: AppearanceSaveError | null
  setTheme: (theme: ThemePreference) => void
  setAccent: (accent: string) => void
  setContrast: (contrast: number) => void
  setDensity: (density: Density) => void
  setTransparency: (transparency: number) => void
  windowTitleBar: TitleBarValue
  windowButtons: WindowButtonsValue
  setWindowTitleBar: (titleBar: TitleBarValue) => void
  setWindowButtons: (buttons: WindowButtonsValue) => void
}

const AppearanceContext = createContext<AppearanceContextValue | null>(null)
const SAVE_DELAY_MS = 250

function systemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function AppearanceProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<AppearanceSettings>(() => loadAppearance())
  const [windowConfig, setWindowConfig] = useState<WindowConfig>(() => ({
    ...DEFAULT_WINDOW_CONFIG,
  }))
  const windowRef = useRef<WindowConfig>(windowConfig)
  const windowDirty = useRef(false)
  const windowSaving = useRef(false)
  const flushWindowRef = useRef<() => void>(() => {})
  const [saveError, setSaveError] = useState<AppearanceSaveError | null>(null)
  const settingsRef = useRef(settings)
  const saveTimer = useRef<number | null>(null)
  const saving = useRef(false)
  const dirty = useRef(false)
  const failedField = useRef('appearance')
  const mounted = useRef(true)
  const flushRef = useRef<() => void>(() => {})
  const [systemDark, setSystemDark] = useState(systemPrefersDark)
  const mode = resolveMode(settings.theme, systemDark)

  const adopt = useCallback((appearance: AppearanceSettings) => {
    const next = { ...DEFAULT_APPEARANCE, ...appearance }
    settingsRef.current = next
    setSettings(next)
    saveAppearance(next)
  }, [])

  const adoptWindow = useCallback((window: WindowConfig) => {
    const next = { ...DEFAULT_WINDOW_CONFIG, ...window }
    windowRef.current = next
    setWindowConfig(next)
  }, [])

  const pending = useCallback(
    () => dirty.current || saving.current || saveTimer.current !== null,
    [],
  )

  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return
    const query = window.matchMedia('(prefers-color-scheme: dark)')
    const update = (event: MediaQueryListEvent | MediaQueryList) => setSystemDark(event.matches)
    update(query)
    if (typeof query.addEventListener === 'function') {
      query.addEventListener('change', update)
      return () => query.removeEventListener('change', update)
    }
    query.addListener(update)
    return () => query.removeListener(update)
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    // The file is the truth; localStorage only prevents a first-paint flash.
    void getConfig()
      .then((snapshot) => {
        if (!cancelled && !pending()) adopt(snapshot.config.appearance)
        if (!cancelled && !windowSaving.current && !windowDirty.current) {
          adoptWindow(snapshot.config.window)
        }
      })
      .catch(() => {})
    void subscribeConfigChanges((snapshot) => {
      if (!cancelled && !pending()) adopt(snapshot.config.appearance)
      if (!cancelled && !windowSaving.current && !windowDirty.current) {
        adoptWindow(snapshot.config.window)
      }
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [adopt, adoptWindow, pending])

  useEffect(() => {
    // The main window, popover and OSD are separate webviews sharing the cache.
    const onStorage = (event: StorageEvent) => {
      if (event.key === STORAGE_KEY && !pending()) adopt(loadAppearance())
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [adopt, pending])

  useLayoutEffect(() => {
    applyAppearance(document.documentElement, settings, mode)
  }, [settings, mode])

  useEffect(() => {
    saveAppearance(settings)
  }, [settings])

  const flush = useCallback(() => {
    if (saveTimer.current !== null) {
      window.clearTimeout(saveTimer.current)
      saveTimer.current = null
    }
    if (saving.current || !dirty.current) return
    dirty.current = false
    saving.current = true
    const payload = settingsRef.current
    void setConfigSection('appearance', payload)
      .then(() => {
        if (mounted.current) setSaveError(null)
      })
      .catch(async (error: unknown) => {
        const message = messageOf(error)
        if (mounted.current) setSaveError({ field: failedField.current, message })
        try {
          const snapshot = await getConfig()
          if (!dirty.current && mounted.current) adopt(snapshot.config.appearance)
        } catch {
          // Keep the shown appearance if the file cannot be re-read.
        }
      })
      .finally(() => {
        saving.current = false
        if (!dirty.current) return
        if (!mounted.current) {
          flushRef.current()
        } else if (saveTimer.current === null) {
          saveTimer.current = window.setTimeout(() => {
            saveTimer.current = null
            flushRef.current()
          }, 0)
        }
      })
  }, [adopt])

  useEffect(() => {
    flushRef.current = flush
  }, [flush])

  const flushWindow = useCallback(() => {
    if (windowSaving.current || !windowDirty.current) return
    windowDirty.current = false
    windowSaving.current = true
    const payload = windowRef.current
    void setConfigSection('window', payload)
      .then((snapshot) => {
        if (!mounted.current) return
        setSaveError(null)
        if (snapshot?.config?.window && !windowDirty.current) adoptWindow(snapshot.config.window)
      })
      .catch(async (error: unknown) => {
        if (mounted.current) setSaveError({ field: 'window', message: messageOf(error) })
        try {
          const snapshot = await getConfig()
          if (!windowDirty.current && mounted.current) adoptWindow(snapshot.config.window)
        } catch {
          // Keep the shown preference if the file cannot be re-read.
        }
      })
      .finally(() => {
        windowSaving.current = false
        if (windowDirty.current) flushWindowRef.current()
      })
  }, [adoptWindow])

  useEffect(() => {
    flushWindowRef.current = flushWindow
  }, [flushWindow])

  useEffect(() => {
    mounted.current = true
    const flushNow = () => {
      if (saveTimer.current !== null) {
        window.clearTimeout(saveTimer.current)
        saveTimer.current = null
      }
      flushRef.current()
    }
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') flushNow()
    }
    window.addEventListener('pagehide', flushNow)
    document.addEventListener('visibilitychange', onVisibility)
    return () => {
      window.removeEventListener('pagehide', flushNow)
      document.removeEventListener('visibilitychange', onVisibility)
      flushNow()
      mounted.current = false
    }
  }, [])

  const commit = useCallback((patch: Partial<AppearanceSettings>, field: string) => {
    const next = { ...settingsRef.current, ...patch }
    settingsRef.current = next
    setSettings(next)
    dirty.current = true
    failedField.current = field
    if (saveTimer.current !== null) window.clearTimeout(saveTimer.current)
    saveTimer.current = window.setTimeout(() => {
      saveTimer.current = null
      flushRef.current()
    }, SAVE_DELAY_MS)
  }, [])

  const setTheme = useCallback((theme: ThemePreference) => commit({ theme }, 'theme'), [commit])
  const setDensity = useCallback((density: Density) => commit({ density }, 'density'), [commit])
  const setAccent = useCallback(
    (accent: string) => {
      const normalized = normalizeHex(accent)
      if (!normalized) return
      commit({ accent: normalized }, 'accent')
    },
    [commit],
  )
  const setContrast = useCallback(
    (contrast: number) => {
      if (!Number.isFinite(contrast)) return
      commit({ contrast: Math.max(0, Math.min(100, Math.round(contrast))) }, 'contrast')
    },
    [commit],
  )
  const setTransparency = useCallback(
    (transparency: number) => {
      if (!Number.isFinite(transparency)) return
      commit({ transparency: Math.max(0, Math.min(100, Math.round(transparency))) }, 'transparency')
    },
    [commit],
  )
  const commitWindow = useCallback((patch: Partial<WindowConfig>) => {
    const next = { ...windowRef.current, ...patch }
    windowRef.current = next
    setWindowConfig(next)
    windowDirty.current = true
    flushWindowRef.current()
  }, [])
  const setWindowTitleBar = useCallback(
    (titleBar: TitleBarValue) => commitWindow({ title_bar: titleBar }),
    [commitWindow],
  )
  const setWindowButtons = useCallback(
    (buttons: WindowButtonsValue) => commitWindow({ buttons }),
    [commitWindow],
  )

  const value = useMemo<AppearanceContextValue>(
    () => ({
      ...settings,
      mode,
      saveError,
      setTheme,
      setAccent,
      setContrast,
      setDensity,
      setTransparency,
      windowTitleBar: windowConfig.title_bar,
      windowButtons: windowConfig.buttons,
      setWindowTitleBar,
      setWindowButtons,
    }),
    [
      settings,
      mode,
      saveError,
      setTheme,
      setAccent,
      setContrast,
      setDensity,
      setTransparency,
      windowConfig,
      setWindowTitleBar,
      setWindowButtons,
    ],
  )

  return <AppearanceContext.Provider value={value}>{children}</AppearanceContext.Provider>
}

export function useAppearance(): AppearanceContextValue {
  const value = useContext(AppearanceContext)
  if (!value) throw new Error('useAppearance must be used inside AppearanceProvider')
  return value
}

/** For components that also render outside the provider (tests, previews). */
export function useOptionalAppearance(): AppearanceContextValue | null {
  return useContext(AppearanceContext)
}

/** Exposed for the early paint in main.tsx. */
export function applyStoredAppearance(): void {
  const settings = typeof window === 'undefined' ? DEFAULT_APPEARANCE : loadAppearance()
  applyAppearance(
    document.documentElement,
    settings,
    resolveMode(settings.theme, systemPrefersDark()),
  )
}
