import React, { act } from 'react';
import { createRoot } from 'test-renderer';
import * as SecureStore from 'expo-secure-store';

import { ThemeProvider, useTheme } from '../ThemeProvider';

jest.mock('expo-secure-store', () => {
  const data = new Map<string, string>();
  return {
    __data: data,
    getItemAsync: jest.fn(async (key: string) => data.get(key) ?? null),
    setItemAsync: jest.fn(async (key: string, value: string) => {
      data.set(key, value);
    }),
  };
});

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

async function flush(): Promise<void> {
  for (let index = 0; index < 6; index += 1) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

describe('ThemeProvider accent persistence', () => {
  beforeEach(() => {
    (SecureStore as unknown as { __data: Map<string, string> }).__data.clear();
    jest.clearAllMocks();
  });

  test('defaults to Graphite and applies and stores a chosen accent', async () => {
    let current: ReturnType<typeof useTheme> | null = null;
    function Probe() {
      current = useTheme();
      return null;
    }
    const root = createRoot();
    act(() => {
      root.render(
        <ThemeProvider>
          <Probe />
        </ThemeProvider>,
      );
    });
    await flush();
    expect(current!.accentName).toBe('Graphite');

    act(() => current!.setAccent('Blue'));
    expect(current!.accentName).toBe('Blue');
    expect(current!.theme.accentName).toBe('Blue');
    expect(SecureStore.setItemAsync).toHaveBeenCalledWith('neutrafi.remote.accent', 'Blue');
    act(() => root.unmount());
  });

  test('renders the stored accent on the first frame after a restart', async () => {
    (SecureStore as unknown as { __data: Map<string, string> }).__data.set(
      'neutrafi.remote.accent',
      'Violet',
    );
    const seen: string[] = [];
    let current: ReturnType<typeof useTheme> | null = null;
    function Probe() {
      current = useTheme();
      seen.push(current.accentName);
      return null;
    }
    const root = createRoot();
    act(() => {
      root.render(
        <ThemeProvider>
          <Probe />
        </ThemeProvider>,
      );
    });
    expect(root.container.children.length).toBe(0);
    await flush();
    expect(current!.accentName).toBe('Violet');
    expect(seen.length).toBeGreaterThan(0);
    expect(seen.every((name) => name === 'Violet')).toBe(true);
    act(() => root.unmount());
  });
});
