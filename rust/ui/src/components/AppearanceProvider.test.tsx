import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import { defaultUserConfig, type ConfigSnapshot } from '@/lib/configTypes'
import { AppearanceProvider, useAppearance } from './AppearanceProvider'

vi.mock('@/lib/configApi', () => ({
  getConfig: vi.fn(),
  setConfigSection: vi.fn(),
  subscribeConfigChanges: vi.fn(),
}))

function snapshotWithContrast(contrast: number): ConfigSnapshot {
  const config = defaultUserConfig()
  config.appearance.contrast = contrast
  return { config, path: 'config.toml', error: null, warnings: [] }
}

function Probe() {
  const { contrast, setContrast } = useAppearance()
  return (
    <>
      <output data-testid="contrast">{contrast}</output>
      <button type="button" onClick={() => setContrast(10)}>
        10
      </button>
      <button type="button" onClick={() => setContrast(20)}>
        20
      </button>
      <button type="button" onClick={() => setContrast(30)}>
        30
      </button>
    </>
  )
}

describe('AppearanceProvider config saves', () => {
  let emitConfig: ((snapshot: ConfigSnapshot) => void) | null = null

  beforeEach(() => {
    vi.useFakeTimers()
    window.localStorage.clear()
    emitConfig = null
    vi.mocked(getConfig).mockResolvedValue(snapshotWithContrast(0))
    vi.mocked(setConfigSection).mockResolvedValue(snapshotWithContrast(30))
    vi.mocked(subscribeConfigChanges).mockImplementation(async (onChange) => {
      emitConfig = onChange
      return () => {}
    })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.clearAllMocks()
  })

  it('saves once after a pause with the last slider value', async () => {
    render(
      <AppearanceProvider>
        <Probe />
      </AppearanceProvider>,
    )
    await act(async () => {
      await Promise.resolve()
    })
    fireEvent.click(screen.getByText('10'))
    await act(async () => {
      await vi.advanceTimersByTimeAsync(100)
    })
    fireEvent.click(screen.getByText('20'))
    await act(async () => {
      await vi.advanceTimersByTimeAsync(100)
    })
    fireEvent.click(screen.getByText('30'))
    expect(screen.getByTestId('contrast')).toHaveTextContent('30')
    await act(async () => {
      await vi.advanceTimersByTimeAsync(249)
    })
    expect(setConfigSection).not.toHaveBeenCalled()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(setConfigSection).toHaveBeenCalledTimes(1)
    expect(setConfigSection).toHaveBeenCalledWith(
      'appearance',
      expect.objectContaining({ contrast: 30 }),
    )
  })

  it('ignores an old config event while a local change waits or saves', async () => {
    let finish: (value: ConfigSnapshot) => void = () => {}
    vi.mocked(setConfigSection).mockImplementation(
      () =>
        new Promise<ConfigSnapshot>((resolve) => {
          finish = resolve
        }),
    )
    render(
      <AppearanceProvider>
        <Probe />
      </AppearanceProvider>,
    )
    await act(async () => {
      await Promise.resolve()
    })
    fireEvent.click(screen.getByText('30'))
    act(() => emitConfig?.(snapshotWithContrast(10)))
    expect(screen.getByTestId('contrast')).toHaveTextContent('30')
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250)
    })
    expect(setConfigSection).toHaveBeenCalledTimes(1)
    // The save is in flight; an old echo still must not move the control back.
    act(() => emitConfig?.(snapshotWithContrast(10)))
    expect(screen.getByTestId('contrast')).toHaveTextContent('30')
    await act(async () => {
      finish(snapshotWithContrast(30))
      await Promise.resolve()
    })
    expect(screen.getByTestId('contrast')).toHaveTextContent('30')
  })

  it('flushes the last value when hidden and when unmounted', async () => {
    const first = render(
      <AppearanceProvider>
        <Probe />
      </AppearanceProvider>,
    )
    await act(async () => {
      await Promise.resolve()
    })
    fireEvent.click(screen.getByText('10'))
    first.unmount()
    expect(setConfigSection).toHaveBeenCalledWith(
      'appearance',
      expect.objectContaining({ contrast: 10 }),
    )

    vi.mocked(setConfigSection).mockClear()
    render(
      <AppearanceProvider>
        <Probe />
      </AppearanceProvider>,
    )
    await act(async () => {
      await Promise.resolve()
    })
    fireEvent.click(screen.getByText('20'))
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'hidden',
    })
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'))
    })
    expect(setConfigSection).toHaveBeenCalledWith(
      'appearance',
      expect.objectContaining({ contrast: 20 }),
    )
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'visible',
    })
  })
})
