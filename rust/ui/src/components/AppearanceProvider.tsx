import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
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

interface AppearanceContextValue extends AppearanceSettings {
  mode: ResolvedTheme
  setTheme: (theme: ThemePreference) => void
  setAccent: (accent: string) => void
  setContrast: (contrast: number) => void
  setDensity: (density: Density) => void
  setTransparency: (transparency: number) => void
}

const AppearanceContext = createContext<AppearanceContextValue | null>(null)

function systemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

export function AppearanceProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<AppearanceSettings>(() => loadAppearance())
  const [systemDark, setSystemDark] = useState(systemPrefersDark)
  const mode = resolveMode(settings.theme, systemDark)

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
    // The main window, popover and OSD are separate webviews sharing one
    // storage: follow a change saved by any of them, live.
    const onStorage = (event: StorageEvent) => {
      if (event.key === STORAGE_KEY) setSettings(loadAppearance())
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [])

  useLayoutEffect(() => {
    applyAppearance(document.documentElement, settings, mode)
  }, [settings, mode])

  useEffect(() => {
    saveAppearance(settings)
  }, [settings])

  const setTheme = useCallback((theme: ThemePreference) => {
    setSettings((current) => ({ ...current, theme }))
  }, [])

  const setAccent = useCallback((accent: string) => {
    const normalized = normalizeHex(accent)
    if (!normalized) return
    setSettings((current) => ({ ...current, accent: normalized }))
  }, [])

  const setContrast = useCallback((contrast: number) => {
    if (!Number.isFinite(contrast)) return
    setSettings((current) => ({
      ...current,
      contrast: Math.max(0, Math.min(100, Math.round(contrast))),
    }))
  }, [])

  const setDensity = useCallback((density: Density) => {
    setSettings((current) => ({ ...current, density }))
  }, [])

  const setTransparency = useCallback((transparency: number) => {
    if (!Number.isFinite(transparency)) return
    setSettings((current) => ({
      ...current,
      transparency: Math.max(0, Math.min(100, Math.round(transparency))),
    }))
  }, [])

  const value = useMemo<AppearanceContextValue>(
    () => ({ ...settings, mode, setTheme, setAccent, setContrast, setDensity, setTransparency }),
    [settings, mode, setTheme, setAccent, setContrast, setDensity, setTransparency],
  )

  return <AppearanceContext.Provider value={value}>{children}</AppearanceContext.Provider>
}

export function useAppearance(): AppearanceContextValue {
  const value = useContext(AppearanceContext)
  if (!value) throw new Error('useAppearance must be used inside AppearanceProvider')
  return value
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
