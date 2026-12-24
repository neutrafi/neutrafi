import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { switchStatus } from '@/lib/switchStatus'
import { MainSwitchControls } from './MainSwitchControls'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as api from '@/lib/api'
import { mockSetCorrectionFault, resetMockBackend } from '@/lib/mock'

function Harness({ initial = true, error = null }: { initial?: boolean; error?: string | null }) {
  const [enabled, setEnabled] = useState(initial)
  const [bypassed, setBypassed] = useState(false)
  return (
    <CorrectionProvider
      enabled={enabled}
      onEnabledChange={setEnabled}
      onBypassChange={setBypassed}
      plays={enabled && !bypassed ? 'Studio room' : 'Original sound'}
      error={error}
    >
      <MainSwitchControls />
      <output data-testid="enabled">{enabled ? 'on' : 'off'}</output>
    </CorrectionProvider>
  )
}

async function startAudio() {
  const start = await screen.findByTestId('audio-start')
  fireEvent.click(start)
  await waitFor(() => expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument())
}

describe('switchStatus', () => {
  const on = {
    enabled: true,
    bypassed: false,
    running: true,
    plays: 'Studio room',
  }
  const label = (change: Partial<Parameters<typeof switchStatus>[0]>) =>
    switchStatus({ ...on, ...change }).label

  it('names what is in the sound', () => {
    expect(label({})).toBe('On · Studio room')
    // A comparison takes out the correction and leaves the EQ on.
    expect(label({ bypassed: true, plays: 'EQ only' })).toBe('Bypassed · EQ only')
    expect(label({ enabled: false, plays: 'Original sound' })).toBe('Off · Original sound')
    // Until the desktop confirms a change, only the state is known.
    expect(label({ plays: '' })).toBe('On')
  })

  it('says On only while audio runs through Neutrafi', () => {
    expect(label({ running: false })).toBe('Not running')
    expect(label({ running: false, measuring: true })).toBe('Measuring')
    expect(label({ faulted: true })).toBe('Stopped')
    expect(label({ enabled: false, running: false, steppedAside: true })).toBe('Direct to device')
    expect(label({ steppedAside: true })).toBe('On · Studio room')
  })
})

describe('MainSwitchControls', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('shows an error next to the switch', () => {
    render(<Harness error="Correction could not be saved." />)
    expect(screen.getByRole('alert')).toHaveTextContent('Correction could not be saved.')
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('shows the Windows ready notice before the first sound', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=ready')
    render(<Harness />)
    expect(await screen.findByTestId('effect-message')).toHaveTextContent(
      'Ready. Neutrafi starts with the next sound.',
    )
    await waitFor(() =>
      expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Studio room'),
    )
    window.history.replaceState({}, '', '/')
  })

  it('shows the Windows refused message with Restart Neutrafi', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=refused')
    render(<Harness />)
    expect(await screen.findByTestId('correction-fault')).toHaveTextContent(
      'Windows refused the Neutrafi settings (bad_json). Restart Neutrafi to try again.',
    )
    expect(screen.getByTestId('correction-restart')).toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says why a Windows output format cannot be corrected, with nothing to start', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=unsupported_format')
    render(<Harness />)
    expect(await screen.findByTestId('effect-message')).toHaveTextContent(
      'Neutrafi needs 2 to 8 channels',
    )
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Not running')
    expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says Not running until the system-audio path starts', async () => {
    render(<Harness />)
    await waitFor(() =>
      expect(screen.getByTestId('switch-status')).toHaveTextContent('Not running'),
    )
    expect(screen.getByTestId('switch-status')).toHaveClass(
      'text-[var(--nf-color-feedback-warning)]',
    )
    await startAudio()
    await waitFor(() =>
      expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Studio room'),
    )
  })

  it('says Stopped and offers a restart after a correction fault', async () => {
    mockSetCorrectionFault(true)
    render(<Harness />)
    await startAudio()
    await waitFor(() =>
      expect(screen.getByTestId('correction-fault')).toHaveTextContent(
        'Neutrafi stopped after an internal error. You hear the original sound.',
      ),
    )
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Stopped')

    fireEvent.click(screen.getByTestId('correction-restart'))
    await waitFor(() => expect(screen.queryByTestId('correction-fault')).not.toBeInTheDocument())
    expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Studio room')
  })

  it('says why audio could not start next to Retry', async () => {
    const start = vi.spyOn(api, 'startAudio').mockRejectedValue(new Error('No default output.'))
    render(<Harness />)
    fireEvent.click(await screen.findByTestId('audio-start'))
    expect(await screen.findByText('No default output.')).toBeInTheDocument()
    expect(screen.getByTestId('audio-start')).toHaveTextContent('Retry')
    start.mockRestore()
  })

  it('bypasses momentarily without turning Neutrafi off', async () => {
    render(<Harness />)
    await startAudio()
    const switchControl = screen.getByRole('switch', { name: 'Neutrafi' })
    const bypass = screen.getByTestId('bypass-button')
    expect(switchControl).toBeChecked()

    fireEvent.pointerDown(bypass)
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Bypassed · Original sound')

    fireEvent.pointerUp(bypass)
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
    expect(switchControl).toBeChecked()
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
  })

  it('latches after 600 ms and stays bypassed while Neutrafi remains on', async () => {
    render(<Harness />)
    await startAudio()
    vi.useFakeTimers()
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    act(() => {
      vi.advanceTimersByTime(650)
    })
    fireEvent.pointerUp(bypass)
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
    expect(bypass).toHaveTextContent('Bypassed · press to restore')
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
    expect(screen.getByRole('switch', { name: 'Neutrafi' })).toBeChecked()
  })

  it('does not restore a latched bypass after Neutrafi is cycled off and on', async () => {
    render(<Harness />)
    await startAudio()
    vi.useFakeTimers()
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    act(() => {
      vi.advanceTimersByTime(650)
    })
    fireEvent.pointerUp(bypass)
    expect(bypass).toHaveAttribute('aria-pressed', 'true')

    const switchControl = screen.getByRole('switch', { name: 'Neutrafi' })
    fireEvent.click(switchControl)
    expect(screen.getByTestId('enabled')).toHaveTextContent('off')
    fireEvent.click(switchControl)
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
    expect(screen.getByTestId('bypass-button')).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Studio room')
  })

  it('disables bypass when Neutrafi is switched off', async () => {
    render(<Harness />)
    await screen.findByTestId('audio-start')
    fireEvent.click(screen.getByRole('switch', { name: 'Neutrafi' }))
    expect(screen.getByTestId('enabled')).toHaveTextContent('off')
    expect(screen.getByTestId('bypass-button')).toBeDisabled()
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Off · Original sound')
    expect(screen.getByText('Turn Neutrafi on to bypass.')).toBeInTheDocument()
  })

  it('says what macOS waits for while a start is under way', async () => {
    const read = vi.spyOn(api, 'audioStatus').mockResolvedValue({
      running: false,
      starting: true,
      sampleRate: 0,
      bufferFrames: 0,
      message: 'Waiting for permission: answer macOS.',
    })
    render(<Harness />)
    expect(await screen.findByText(/Waiting for permission: answer macOS\./)).toBeInTheDocument()
    expect(screen.getByTestId('audio-start')).toBeDisabled()
    read.mockRestore()
  })

  it('holds bypass with the B key and releases on key up', async () => {
    render(<Harness />)
    await startAudio()
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.keyDown(window, { key: 'b' })
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Bypassed · Original sound')
    fireEvent.keyUp(window, { key: 'b' })
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
  })

  it('holds bypass from the focused button with Space and announces the state', async () => {
    render(<Harness />)
    await startAudio()
    const bypass = screen.getByTestId('bypass-button')
    expect(bypass).toHaveAttribute('aria-keyshortcuts', 'B')
    bypass.focus()
    fireEvent.keyDown(bypass, { key: ' ' })
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('switch-status')).toHaveAttribute('role', 'status')
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Bypassed · Original sound')
    fireEvent.keyUp(bypass, { key: ' ' })
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
  })

  it('ignores the B key while typing in a field', async () => {
    render(
      <>
        <Harness />
        <input aria-label="notes" />
      </>,
    )
    await screen.findByTestId('audio-start')
    const field = screen.getByLabelText('notes')
    fireEvent.keyDown(field, { key: 'b' })
    expect(screen.getByTestId('bypass-button')).toHaveAttribute('aria-pressed', 'false')
  })

  it('bypasses with the main button of a mouse only', async () => {
    render(<Harness />)
    const bypass = await screen.findByTestId('bypass-button')
    fireEvent.pointerDown(bypass, { button: 2 })
    fireEvent.pointerDown(bypass, { button: 1 })
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
    fireEvent.pointerDown(bypass, { button: 0 })
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
  })
})
