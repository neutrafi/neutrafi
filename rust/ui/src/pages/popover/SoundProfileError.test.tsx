import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import { PopoverPage } from '../PopoverPage'

vi.mock('@/popover/trayApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/popover/trayApi')>()),
  applyProfile: vi.fn().mockRejectedValue(new Error('the switch was refused')),
}))

describe('PopoverPage profile switch', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  it('shows a refused profile switch instead of failing silently', async () => {
    render(<PopoverPage />)
    fireEvent.click(await screen.findByTestId('profile-chip'))
    const other = (await screen.findAllByRole('menuitemradio')).find(
      (item) => item.getAttribute('aria-checked') === 'false',
    )
    if (!other) throw new Error('the mock backend needs a second profile')
    fireEvent.click(other)
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent(
        "Couldn't switch profile. the switch was refused",
      ),
    )
  })
})
