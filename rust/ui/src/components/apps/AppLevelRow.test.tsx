import { act, fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { AppLevel } from '@/lib/appsApi'
import { AppLevelRow } from './AppLevelRow'

const app: AppLevel = {
  id: 'com.example.player',
  name: 'Player',
  identifier: 'com.example.player',
  initial: 'P',
  color: '#2F4A63',
  level: 80,
  muted: false,
  status: 'active',
  activity: 0,
}

describe('AppLevelRow level slider', () => {
  it('follows the pointer, throttles writes and sends the final level on release', async () => {
    vi.useFakeTimers()
    const onLevelChange = vi.fn(async () => {})
    render(
      <AppLevelRow
        app={app}
        disabled={false}
        supportsExclusions
        onLevelChange={onLevelChange}
        onMutedChange={vi.fn()}
        onRemove={vi.fn()}
        onOpenExclusions={vi.fn()}
      />,
    )
    const slider = screen.getByLabelText('Player level')
    for (const value of [70, 60, 50]) fireEvent.change(slider, { target: { value } })
    // The thumb shows the newest value even though the app still reports 80.
    expect(slider).toHaveValue('50')
    await act(async () => {})
    expect(onLevelChange).toHaveBeenCalledTimes(1)
    expect(onLevelChange).toHaveBeenLastCalledWith(70)

    await act(async () => {
      fireEvent.pointerUp(slider)
      await vi.runAllTimersAsync()
    })
    expect(onLevelChange).toHaveBeenLastCalledWith(50)
    vi.useRealTimers()
  })
})
