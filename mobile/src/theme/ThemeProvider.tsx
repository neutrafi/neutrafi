import React, { createContext, useContext, useMemo } from 'react';
import { useColorScheme } from 'react-native';

import { themes, type Theme, type ThemeMode } from './tokens';

interface ThemeContextValue {
  mode: ThemeMode;
  theme: Theme;
}

const ThemeContext = createContext<ThemeContextValue>({
  mode: 'light',
  theme: themes.light,
});

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const scheme = useColorScheme();
  const value = useMemo<ThemeContextValue>(() => {
    const mode: ThemeMode = scheme === 'dark' ? 'dark' : 'light';
    return { mode, theme: themes[mode] };
  }, [scheme]);

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  return useContext(ThemeContext);
}
