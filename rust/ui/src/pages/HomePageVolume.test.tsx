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
    device: null as null,
    reason: null as string | null,
    muted: false,
    writeError: null as string | null,
    setValue: vi.fn(),
    toggleMute: vi.fn(),
  },
}))

vi.mock('@/hooks/useMasterVolume', () => ({ useMasterVolume: () => state.master }))

function renderHome() {
  render(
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
          sampleRate={48000}
        />
      </CorrectionProvider>
    </AppearanceProvider>,
  )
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

  it('shows Muted and an Unmute button instead of the reason on a muted output', () => {
    state.master.muted = true
    renderHome()
    expect(screen.getByText('Muted')).toBeInTheDocument()
    const unmute = screen.getByRole('button', { name: 'Unmute' })
    fireEvent.click(unmute)
    expect(state.master.toggleMute).toHaveBeenCalledTimes(1)
    expect(
      screen.queryByText(
        "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier.",
      ),
    ).toBeNull()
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
})
