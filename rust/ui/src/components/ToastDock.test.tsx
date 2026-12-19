import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ToastDock } from '@/components/ToastDock'

describe('ToastDock', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  it('shows a repeated message again when it arrives as a new message', () => {
    vi.useFakeTimers()
    const { rerender } = render(<ToastDock message={{ text: 'Applied', tone: 'good' }} />)
    expect(screen.getByTestId('toast')).toHaveTextContent('Applied')

    act(() => vi.advanceTimersByTime(4500))
    expect(screen.getByTestId('toast')).toHaveTextContent('')

    rerender(<ToastDock message={{ text: 'Applied', tone: 'good' }} />)
    expect(screen.getByTestId('toast')).toHaveTextContent('Applied')
  })

  it('keeps errors until they are dismissed and lets them wrap', async () => {
    const user = userEvent.setup()
    vi.useFakeTimers({ shouldAdvanceTime: true })
    render(<ToastDock message={{ text: 'EQ failed: a long reason', tone: 'error' }} />)

    act(() => vi.advanceTimersByTime(10_000))
    expect(screen.getByTestId('toast')).toHaveTextContent('EQ failed: a long reason')
    expect(screen.getByText('EQ failed: a long reason')).toHaveClass('line-clamp-2')

    await user.click(screen.getByRole('button', { name: 'Dismiss message' }))
    expect(screen.getByTestId('toast')).toHaveTextContent('')
  })
})
