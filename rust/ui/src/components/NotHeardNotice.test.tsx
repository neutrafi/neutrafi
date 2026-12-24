import { render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { NotHeardNotice } from './NotHeardNotice'

describe('NotHeardNotice', () => {
  beforeEach(() => {
    resetMockBackend()
  })
  afterEach(() => {
    window.history.replaceState({}, '', '/')
  })

  it.each([
    ['not_set_up', 'Your EQ is not heard. Neutrafi is not set up on Speakers.', 'Set up'],
    ['unsupported_format', 'Your EQ is not heard. This output plays 1 channel at 48 kHz.', null],
  ])(
    '%s on Windows: gives the real reason instead of a Start button',
    async (state, text, button) => {
      window.history.replaceState({}, '', `/?platform=win&mockEffect=${state}`)
      const { container } = render(
        <CorrectionProvider enabled onEnabledChange={() => {}}>
          <NotHeardNotice effect="your EQ is not heard" />
        </CorrectionProvider>,
      )
      await waitFor(() => expect(container).toHaveTextContent(text))
      const buttons = screen.queryAllByRole('button').map((element) => element.textContent)
      expect(buttons).toEqual(button ? [button] : [])
    },
  )

  it('offers no Start button while a measurement runs', async () => {
    const audio = await api.audioStatus()
    const status = vi
      .spyOn(api, 'audioStatus')
      .mockResolvedValue({ ...audio, running: false, measuring: true })
    const { container } = render(
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <NotHeardNotice effect="your EQ is not heard. You can still edit it" />
      </CorrectionProvider>,
    )
    await waitFor(() =>
      expect(container).toHaveTextContent(
        'A measurement is running, so your EQ is not heard. You can still edit it.',
      ),
    )
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
    status.mockRestore()
  })
})
