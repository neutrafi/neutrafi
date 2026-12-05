import { act, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { CorrectionControls } from './CorrectionControls'
import { CorrectionProvider } from '@/hooks/useCorrection'

function Harness({ initial = true }: { initial?: boolean }) {
  const [enabled, setEnabled] = useState(initial)
  return (
    <CorrectionProvider enabled={enabled} onEnabledChange={setEnabled}>
      <CorrectionControls />
      <output data-testid="enabled">{enabled ? 'on' : 'off'}</output>
    </CorrectionProvider>
  )
}

describe('CorrectionControls', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  it('bypasses momentarily without turning Correction off', () => {
    render(<Harness />)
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

  it('latches after 600 ms and stays bypassed while Correction remains on', () => {
    vi.useFakeTimers()
    render(<Harness />)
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

  it('does not restore a latched bypass after Correction is cycled off and on', () => {
    vi.useFakeTimers()
    render(<Harness />)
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
      'Correction On · speaker & room',
    )
  })

  it('disables bypass when Correction is switched off', () => {
    render(<Harness />)
    fireEvent.click(screen.getByRole('switch', { name: 'Correction' }))
    expect(screen.getByTestId('enabled')).toHaveTextContent('off')
    expect(screen.getByTestId('bypass-button')).toBeDisabled()
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Correction Off')
  })

  it('holds bypass with the B key and releases on key up', () => {
    render(<Harness />)
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.keyDown(window, { key: 'b' })
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Bypassed')
    fireEvent.keyUp(window, { key: 'b' })
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByTestId('enabled')).toHaveTextContent('on')
  })

  it('holds bypass from the focused button with Space and announces the state', () => {
    render(<Harness />)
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

  it('ignores the B key while typing in a field', () => {
    render(
      <>
        <Harness />
        <input aria-label="notes" />
      </>,
    )
    const field = screen.getByLabelText('notes')
    fireEvent.keyDown(field, { key: 'b' })
    expect(screen.getByTestId('bypass-button')).toHaveAttribute('aria-pressed', 'false')
  })
})
