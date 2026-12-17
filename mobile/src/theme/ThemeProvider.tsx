import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { useColorScheme } from 'react-native';
import * as SecureStore from 'expo-secure-store';

import { ACCENTS, DEFAULT_ACCENT, makeTheme, themes, type AccentName, type Theme, type ThemeMode } from './tokens';

const ACCENT_KEY = 'neutrafi.remote.accent';

interface ThemeContextValue {
  mode: ThemeMode;
  theme: Theme;
  accentName: AccentName;
  setAccent: (accent: AccentName) => void;
}

const ThemeContext = createContext<ThemeContextValue>({
  mode: 'light',
  theme: themes.light,
  accentName: DEFAULT_ACCENT,
  setAccent: () => undefined,
});

function isAccentName(value: string | null): value is AccentName {
  return value !== null && Object.prototype.hasOwnProperty.call(ACCENTS, value);
}

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const scheme = useColorScheme();
  const [accentName, setAccentName] = useState<AccentName>(DEFAULT_ACCENT);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void SecureStore.getItemAsync(ACCENT_KEY)
      .then((stored) => {
        if (!cancelled && isAccentName(stored)) setAccentName(stored);
      })
      .catch(() => {
        // Missing secure storage falls back to Graphite.
      })
      .finally(() => {
        if (!cancelled) setLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const setAccent = useCallback((next: AccentName) => {
    setAccentName(next);
    void SecureStore.setItemAsync(ACCENT_KEY, next).catch(() => {
      // The choice still applies for this run when storage is unavailable.
    });
  }, []);

  const value = useMemo<ThemeContextValue>(() => {
    const mode: ThemeMode = scheme === 'dark' ? 'dark' : 'light';
    return { mode, theme: makeTheme(mode, accentName), accentName, setAccent };
  }, [accentName, scheme, setAccent]);

  // Do not paint the default accent before the stored choice is known, so the
  // first frame after a restart already has the chosen accent.
  if (!loaded) return null;

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  return useContext(ThemeContext);
}
