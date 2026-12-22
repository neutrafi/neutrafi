import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { resetMockBackend, resetOutputsMock } from '@/lib/mock'

import { PopoverPage } from '../PopoverPage'

describe('PopoverPage correction switch', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  it('says why the switch did not work and shows the state that is true', async () => {
    const refused = vi
      .spyOn(api, 'correctionSetEnabled')
      .mockRejectedValueOnce(new Error('the audio engine is busy'))
    render(<PopoverPage />)
    const toggle = await screen.findByTestId('correction-switch')
    await waitFor(() => expect(toggle).toBeChecked())
    fireEvent.click(toggle)
    expect(await screen.findByTestId('correction-error')).toHaveTextContent(
      'the audio engine is busy',
    )
    expect(toggle).toBeChecked()

    // The next command that works takes the message away.
    fireEvent.click(toggle)
    await waitFor(() => expect(toggle).not.toBeChecked())
    expect(screen.queryByTestId('correction-error')).not.toBeInTheDocument()
    refused.mockRestore()
  })
})
