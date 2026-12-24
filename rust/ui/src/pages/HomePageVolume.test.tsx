import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import { HomePage } from './HomePage'

const state = vi.hoisted(() => ({
  master: {
    value: 56,
    loaded: true,
    writable: true,
    mode: 'hardware' as const,
    path: 'hardware',
    deviceId: 'out-main',
    output: null as null,
    outputError: null,
    reason: null as string | null,
    muted: false,
    writeError: null as string | null,
    setValue: vi.fn(),
    toggleMute: vi.fn(),
  },
}))

vi.mock('@/hooks/useMasterVolume', () => ({ useMasterVolume: () => state.master }))

function home() {
  return (
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <HomePage
          settings={defaultSettings()}
          correction={null}
          targetValues={DEFAULT_TARGET_VALUES}
          targetPoints={[]}
          targetPreset="preference"
          profileName="Living room"
          profileMeta="Speaker & room"
          onTabChange={() => {}}
        />
      </CorrectionProvider>
    </AppearanceProvider>
  )
}

function renderHome() {
  return render(home())
}

describe('Home master volume state', () => {
  beforeEach(() => {
    resetMockBackend()
    window.localStorage.clear()
    state.master.reason = null
    state.master.muted = false
    state.master.writeError = null
    state.master.setValue.mockReset()
    state.master.toggleMute.mockReset()
  })

  it('shows Muted, an Unmute button and why the knob is off on a muted output', () => {
    state.master.muted = true
    state.master.reason = 'This output has no volume control.'
    renderHome()
    expect(screen.getByText('Muted')).toBeInTheDocument()
    const unmute = screen.getByRole('button', { name: 'Unmute' })
    fireEvent.click(unmute)
    expect(state.master.toggleMute).toHaveBeenCalledTimes(1)
    expect(screen.getByText('This output has no volume control.')).toBeInTheDocument()
  })

  it('shows the write error as an alert on Home', () => {
    state.master.writeError = "Couldn't change the volume. Device busy."
    renderHome()
    expect(screen.getByRole('alert')).toHaveTextContent("Couldn't change the volume. Device busy.")
  })

  it('keeps showing the reason when the output is not muted', () => {
    state.master.reason =
      "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier."
    renderHome()
    expect(
      screen.getByText(
        "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier.",
      ),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Unmute' })).toBeNull()
  })

  it('ends a drag of the knob when another output takes over', () => {
    HTMLElement.prototype.setPointerCapture = vi.fn()
    const knob = () => screen.getByRole('slider', { name: 'Master volume' })
    const { rerender } = renderHome()
    fireEvent.pointerDown(knob(), { pointerId: 1, clientY: 100 })
    fireEvent.pointerMove(knob(), { pointerId: 1, clientY: 90 })
    expect(state.master.setValue).toHaveBeenLastCalledWith(61)

    state.master.deviceId = 'out-builtin'
    rerender(home())
    fireEvent.pointerMove(knob(), { pointerId: 1, clientY: 88 })
    expect(state.master.setValue).toHaveBeenCalledTimes(1)
  })
})
