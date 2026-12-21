import { render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import { resetOutputsMock } from '@/lib/outputsApi'
import { PopoverPage } from './PopoverPage'

describe('PopoverPage stepped aside status', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('says Direct to device in the header while bit-perfect keeps Neutrafi out of the path', async () => {
    mockState.correction = {
      ...mockState.correction,
      settings: { ...mockState.correction.settings, enabled: false },
    }
    vi.spyOn(api, 'audioStatus').mockResolvedValue({
      running: false,
      sampleRate: 0,
      bufferFrames: 0,
      message: 'Preview only.',
      steppedAside: true,
    })
    render(<PopoverPage />)
    await waitFor(() =>
      expect(screen.getByTestId('status-badge')).toHaveTextContent('Direct to device'),
    )
  })
})
