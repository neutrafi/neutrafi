import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { correctionStatus } from '@/lib/correctionStatus'
import { CorrectionControls } from './CorrectionControls'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as api from '@/lib/api'
import { mockSetCorrectionFault, resetMockBackend } from '@/lib/mock'

function Harness({ initial = true, error = null }: { initial?: boolean; error?: string | null }) {
  const [enabled, setEnabled] = useState(initial)
  return (
    <CorrectionProvider enabled={enabled} onEnabledChange={setEnabled} error={error}>
      <CorrectionControls />
      <output data-testid="enabled">{enabled ? 'on' : 'off'}</output>
    </CorrectionProvider>
  )
}

async function startAudio() {
  const start = await screen.findByTestId('audio-start')
  fireEvent.click(start)
  await waitFor(() => expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument())
}

describe('correctionStatus', () => {
  it('says Direct to device while stepped aside and Correction off', () => {
    const off = { enabled: false, bypassed: false, running: false }
    expect(correctionStatus({ ...off, steppedAside: true }).label).toBe('Direct to device')
    expect(correctionStatus(off).label).toBe('Correction off')
    const on = { enabled: true, bypassed: false, running: true, steppedAside: true }
    expect(correctionStatus(on).label).toBe('Correction on')
  })
})

describe('CorrectionControls', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('shows a Correction error next to the switch', () => {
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
      'Ready. Correction starts with the next sound.',
    )
    await waitFor(() =>
      expect(screen.getByTestId('correction-status')).toHaveTextContent('Correction on'),
    )
    window.history.replaceState({}, '', '/')
  })

  it('shows the Windows refused message with Restart correction', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=refused')
    render(<Harness />)
    expect(await screen.findByTestId('correction-fault')).toHaveTextContent(
      'Windows refused the correction settings (bad_json). Restart correction to try again.',
    )
    expect(screen.getByTestId('correction-restart')).toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says why a Windows output format cannot be corrected, with nothing to start', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=unsupported_format')
    render(<Harness />)
    expect(await screen.findByTestId('effect-message')).toHaveTextContent(
      'Correction needs 2 to 8 channels',
    )
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Not running')
    expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says Not running until the system-audio path starts', async () => {
    render(<Harness />)
    await waitFor(() =>
      expect(screen.getByTestId('correction-status')).toHaveTextContent('Not running'),
    )
    expect(screen.getByTestId('correction-status')).toHaveClass(
      'text-[var(--nf-color-feedback-warning)]',
    )
    await startAudio()
    await waitFor(() =>
      expect(screen.getByTestId('correction-status')).toHaveTextContent(
        'Correction on · speaker & room',
      ),
    )
  })

  it('says Stopped and offers a restart after a correction fault', async () => {
    mockSetCorrectionFault(true)
    render(<Harness />)
    await startAudio()
    await waitFor(() =>
      expect(screen.getByTestId('correction-fault')).toHaveTextContent(
        'Correction stopped after an internal error. Audio is playing uncorrected.',
      ),
    )
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Stopped')

    fireEvent.click(screen.getByTestId('correction-restart'))
    await waitFor(() => expect(screen.queryByTestId('correction-fault')).not.toBeInTheDocument())
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Correction on')
  })

  it('says why audio could not start next to Retry', async () => {
    const start = vi.spyOn(api, 'startAudio').mockRejectedValue(new Error('No default output.'))
    render(<Harness />)
    fireEvent.click(await screen.findByTestId('audio-start'))
    expect(await screen.findByText('No default output.')).toBeInTheDocument()
    expect(screen.getByTestId('audio-start')).toHaveTextContent('Retry')
    start.mockRestore()
  })

  it('bypasses momentarily without turning Correction off', async () => {
    render(<Harness />)
    await startAudio()
    const switchControl = screen.getByRole('switch', { name: 'Correction' })
    const bypass = screen.getByTestId('bypass-button')
    expect(switchControl).toBeChecked()

    fireEvent.pointerDown(bypass)
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Bypassed')

    fireEvent.pointerUp(bypass)
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
    expect(switchControl).toBeChecked()
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
  })

  it('latches after 600 ms and stays bypassed while Correction remains on', async () => {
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
    expect(screen.getByRole('switch', { name: 'Correction' })).toBeChecked()
  })

  it('does not restore a latched bypass after Correction is cycled off and on', async () => {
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

    const switchControl = screen.getByRole('switch', { name: 'Correction' })
    fireEvent.click(switchControl)
    expect(screen.getByTestId('enabled')).toHaveTextContent('off')
    fireEvent.click(switchControl)
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
    expect(screen.getByTestId('bypass-button')).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByTestId('correction-status')).toHaveTextContent(
      'Correction on · speaker & room',
    )
  })

  it('disables bypass when Correction is switched off', async () => {
    render(<Harness />)
    await screen.findByTestId('audio-start')
    fireEvent.click(screen.getByRole('switch', { name: 'Correction' }))
    expect(screen.getByTestId('enabled')).toHaveTextContent('off')
    expect(screen.getByTestId('bypass-button')).toBeDisabled()
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Correction off')
    expect(screen.getByText('Turn Correction on to bypass.')).toBeInTheDocument()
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
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Bypassed')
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
    expect(screen.getByTestId('correction-status')).toHaveAttribute('role', 'status')
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Bypassed')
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
})
