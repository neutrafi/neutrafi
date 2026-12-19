import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as diag from '@/lib/diagnosticsApi'
import type { DropoutStatus } from '@/lib/diagnosticsApi'
import { DROPOUT_POLL_MS, DropoutsCard } from '@/pages/settings/DropoutsCard'

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsDropouts: vi.fn(),
}))

const read = vi.mocked(diag.diagnosticsDropouts)

const counted: DropoutStatus = {
  available: true,
  launchedAt: '2026-12-19T10:00:00Z',
  counts: { overloads: 2, underruns: 5, panics: 0 },
}

describe('DropoutsCard', () => {
  beforeEach(() => {
    read.mockReset()
    read.mockResolvedValue(counted)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('shows the three counts since launch', async () => {
    render(<DropoutsCard />)

    expect(await screen.findByTestId('dropouts-overloads')).toHaveTextContent('2')
    expect(screen.getByTestId('dropouts-underruns')).toHaveTextContent('5')
    expect(screen.getByTestId('dropouts-panics')).toHaveTextContent('0')
  })

  it('says the counts are not available when the platform has no audio callbacks', async () => {
    read.mockResolvedValue({ available: false, launchedAt: counted.launchedAt, counts: null })
    render(<DropoutsCard />)

    expect(await screen.findByText(/Not available on this platform/)).toBeInTheDocument()
    expect(screen.queryByTestId('dropouts-overloads')).not.toBeInTheDocument()
  })

  it('polls while mounted and stops when unmounted', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: false })
    const view = render(<DropoutsCard />)
    await act(async () => {})
    expect(read).toHaveBeenCalledTimes(1)

    await act(async () => {
      vi.advanceTimersByTime(DROPOUT_POLL_MS)
    })
    expect(read).toHaveBeenCalledTimes(2)

    view.unmount()
    await act(async () => {
      vi.advanceTimersByTime(DROPOUT_POLL_MS * 3)
    })
    expect(read).toHaveBeenCalledTimes(2)
  })
})
