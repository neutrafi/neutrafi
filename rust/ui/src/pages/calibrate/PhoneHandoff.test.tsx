import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { PairingQuestion } from '@/components/remote/PairingQuestion'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { PhoneHandoff } from '@/pages/calibrate/PhoneHandoff'

describe('PhoneHandoff', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('starts a measurement and pairs in the browser mock', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    render(
      <>
        <PhoneHandoff name="Studio room" pointCount={9} onClose={onClose} />
        <PairingQuestion />
      </>,
    )

    expect(await screen.findByTestId('phone-handoff-code')).toHaveTextContent('428 137')
    expect(screen.getByText('Open Neutrafi Remote on the phone')).toBeInTheDocument()
    expect(await screen.findByText('Waiting for your phone…')).toBeInTheDocument()
    expect(screen.queryByTestId('phone-handoff-count')).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Simulate pairing' }))
    expect(screen.queryByText('Pixel 8 connected')).not.toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: 'Allow' }))
    expect(await screen.findByText('Pixel 8 connected')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Continue on desktop' }))
    expect(onClose).toHaveBeenCalled()
    const status = await api.remoteSurveyStatus()
    expect(status.active).toBe(true)
    expect(status.phoneConnected).toBe(true)
  })

  it('closing the sheet keeps the measurement running', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    render(<PhoneHandoff onClose={onClose} />)
    await screen.findByTestId('phone-handoff-code')
    expect(screen.queryByRole('button', { name: 'Stop measurement' })).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Close' }))
    expect(onClose).toHaveBeenCalled()
    expect((await api.remoteSurveyStatus()).active).toBe(true)
  })
})
