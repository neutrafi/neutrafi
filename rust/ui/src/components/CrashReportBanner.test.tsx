import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CRASH_OFFER_KEY, CrashReportBanner } from '@/components/CrashReportBanner'
import * as diag from '@/lib/diagnosticsApi'

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsPendingCrash: vi.fn(async () => 'crash-20261218-120000.txt'),
  diagnosticsOpenBugReport: vi.fn(async () => undefined),
}))

describe('CrashReportBanner', () => {
  beforeEach(() => {
    window.localStorage.clear()
    vi.mocked(diag.diagnosticsPendingCrash).mockResolvedValue('crash-20261218-120000.txt')
  })

  it('offers the report once per crash file', async () => {
    const user = userEvent.setup()
    const { unmount } = render(<CrashReportBanner />)

    expect(await screen.findByText('Neutrafi quit unexpectedly')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save report' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Report on GitHub' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByText('Neutrafi quit unexpectedly')).not.toBeInTheDocument()
    expect(window.localStorage.getItem(CRASH_OFFER_KEY)).toBe('"crash-20261218-120000.txt"')
    unmount()

    render(<CrashReportBanner />)
    await waitFor(() => expect(diag.diagnosticsPendingCrash).toHaveBeenCalledTimes(2))
    expect(screen.queryByText('Neutrafi quit unexpectedly')).not.toBeInTheDocument()
  })

  it('stays hidden when no crash file exists', async () => {
    vi.mocked(diag.diagnosticsPendingCrash).mockResolvedValue(null)
    render(<CrashReportBanner />)
    await waitFor(() => expect(diag.diagnosticsPendingCrash).toHaveBeenCalled())
    expect(screen.queryByTestId('crash-report-banner')).not.toBeInTheDocument()
  })
})
