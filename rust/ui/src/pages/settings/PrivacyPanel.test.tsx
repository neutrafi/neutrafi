import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { storageUsage } from '@/lib/capturePersistence'
import { PrivacyPanel } from './PrivacyPanel'

vi.mock('@/lib/capturePersistence', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/capturePersistence')>()
  return { ...actual, storageUsage: vi.fn(actual.storageUsage) }
})

describe('PrivacyPanel', () => {
  it('shows Unavailable and Retry when the usage read fails, then recovers', async () => {
    const user = userEvent.setup()
    vi.mocked(storageUsage).mockRejectedValueOnce(new Error('disk unreadable'))
    render(<PrivacyPanel />)
    expect(await screen.findByRole('alert')).toHaveTextContent('disk unreadable')
    expect(screen.getByTestId('privacy-usage')).toHaveTextContent('Unavailable')
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.getByTestId('privacy-usage')).toHaveTextContent(' MB'))
    expect(screen.queryByRole('button', { name: 'Retry' })).not.toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('says the stored measurement files are impulse responses, not raw sweeps', () => {
    render(<PrivacyPanel />)
    const row = screen.getByText('Measurement recordings').closest('div')
    expect(row).toHaveTextContent('impulse response')
    expect(row).toHaveTextContent('The raw microphone recording is not kept.')
    expect(row).toHaveTextContent('untouched for 30 days')
    expect(row).not.toHaveTextContent('Raw sweeps')
  })
})
