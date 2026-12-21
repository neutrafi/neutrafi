import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { resetOutputsMock } from '@/lib/outputsApi'
import { OutputsPage } from './OutputsPage'

describe('group trim input', () => {
  beforeEach(() => {
    resetOutputsMock('mac', 'default')
  })

  it('lets the user type a negative trim instead of snapping it to zero', async () => {
    const user = userEvent.setup()
    render(<OutputsPage />)
    await user.click(await screen.findByRole('button', { name: 'Groups' }))
    const trim = await screen.findByRole('spinbutton', {
      name: 'Trim for Nearfields in Studio pair',
    })
    expect(trim).toHaveValue(-1)
    await user.clear(trim)
    await user.type(trim, '-6')
    await waitFor(() => expect(trim).toHaveValue(-6))
  })
})
