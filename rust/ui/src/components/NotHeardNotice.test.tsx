import { render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { resetMockBackend } from '@/lib/mock'
import { NotHeardNotice } from './NotHeardNotice'

describe('NotHeardNotice on a Windows output that keeps correction from running', () => {
  beforeEach(() => {
    resetMockBackend()
  })
  afterEach(() => {
    window.history.replaceState({}, '', '/')
  })

  it.each([
    ['not_set_up', 'Your EQ is not heard. Correction is not set up on Speakers.', 'Set up'],
    [
      'enhancements_off',
      'Your EQ is not heard. Audio enhancements are off for Speakers.',
      'Open Sound settings',
    ],
    ['unsupported_format', 'Your EQ is not heard. This output plays 1 channel at 48 kHz.', null],
  ])('%s: gives the real reason instead of a Start button', async (state, text, button) => {
    window.history.replaceState({}, '', `/?platform=win&mockEffect=${state}`)
    const { container } = render(
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <NotHeardNotice effect="your EQ is not heard" />
      </CorrectionProvider>,
    )
    await waitFor(() => expect(container).toHaveTextContent(text))
    const buttons = screen.queryAllByRole('button').map((element) => element.textContent)
    expect(buttons).toEqual(button ? [button] : [])
  })
})
