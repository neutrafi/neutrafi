import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { AppsState } from '@/lib/appsApi'
import { DuckingControls } from './DuckingControls'

const controls = (duckLevel: number, onDuckLevelChange: (level: number) => Promise<void>) => (
  <DuckingControls
    state={{ duckingEnabled: true, duckLevel } as AppsState}
    disabled={false}
    onDuckingChange={vi.fn()}
    onDuckLevelChange={onDuckLevelChange}
  />
)

describe('DuckingControls', () => {
  afterEach(() => vi.useRealTimers())

  it('follows the pointer, writes the settings once per 50 ms and ends on the last level', async () => {
    vi.useFakeTimers()
    const save = vi.fn(async () => {})
    const view = render(controls(35, save))
    const slider = screen.getByLabelText('Duck level')
    for (const value of [36, 37, 38, 39, 40]) fireEvent.change(slider, { target: { value } })
    await act(async () => {})
    expect(save).toHaveBeenCalledTimes(1)
    // The page reads its state every 2 s, also during a drag.
    view.rerender(controls(35, save))
    expect(slider).toHaveValue('40')
    expect(screen.getByText('40%')).toBeInTheDocument()
    await act(async () => {
      fireEvent.pointerUp(slider)
      await vi.runAllTimersAsync()
    })
    expect(save).toHaveBeenCalledTimes(2)
    expect(save).toHaveBeenLastCalledWith(40)
  })
})
