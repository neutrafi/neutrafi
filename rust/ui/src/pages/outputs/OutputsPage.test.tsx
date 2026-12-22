import { act, fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as outputsApi from '@/lib/outputsApi'
import { subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import { OutputsPage } from './OutputsPage'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  subscribeVolumeChanges: vi.fn(),
}))

describe('Outputs page', () => {
  const listeners = new Set<(change: VolumeChange) => void>()

  beforeEach(() => {
    vi.restoreAllMocks()
    listeners.clear()
    vi.mocked(subscribeVolumeChanges).mockImplementation((listener) => {
      listeners.add(listener)
      return Promise.resolve(() => {})
    })
  })

  it('does not say a scan is complete when the outputs could not be read', async () => {
    render(<OutputsPage />)
    const scan = await screen.findByRole('button', { name: 'Scan again' })
    vi.spyOn(outputsApi, 'getOutputsState').mockRejectedValue(new Error('no sound server'))
    fireEvent.click(scan)
    expect(await screen.findByRole('alert')).toHaveTextContent('no sound server')
    await act(async () => {})
    expect(screen.queryByText(/Scan complete/)).not.toBeInTheDocument()
  })
})
