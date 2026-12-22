import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CRASH_OFFER_KEY, CrashReportBanner } from '@/components/CrashReportBanner'
import * as diag from '@/lib/diagnosticsApi'
import { saveReportBundle } from '@/lib/reportBundle'

vi.mock('@/lib/reportBundle', () => ({
  saveReportBundle: vi.fn(),
}))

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

    expect(await screen.findByText('Neutrafi had a problem last time')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save report' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Report on GitHub' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByText('Neutrafi had a problem last time')).not.toBeInTheDocument()
    expect(window.localStorage.getItem(CRASH_OFFER_KEY)).toBe('"crash-20261218-120000.txt"')
    unmount()

    render(<CrashReportBanner />)
    await waitFor(() => expect(diag.diagnosticsPendingCrash).toHaveBeenCalledTimes(2))
    expect(screen.queryByText('Neutrafi had a problem last time')).not.toBeInTheDocument()
  })

  it('stays hidden when no crash file exists', async () => {
    vi.mocked(diag.diagnosticsPendingCrash).mockResolvedValue(null)
    render(<CrashReportBanner />)
    await waitFor(() => expect(diag.diagnosticsPendingCrash).toHaveBeenCalled())
    expect(screen.queryByTestId('crash-report-banner')).not.toBeInTheDocument()
  })

  it('shows where the report was saved and keeps Report on GitHub reachable', async () => {
    const user = userEvent.setup()
    vi.mocked(saveReportBundle).mockResolvedValue({
      path: '/home/someone/Downloads/neutrafi-report.zip',
      overall: 'ok',
      leftOut: [],
    })
    render(<CrashReportBanner />)

    await user.click(await screen.findByRole('button', { name: 'Save report' }))

    expect(
      await screen.findByText(
        'Report saved to /home/someone/Downloads/neutrafi-report.zip. Attach this zip to a GitHub issue. It includes the crash file.',
      ),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Save report' })).not.toBeInTheDocument()
    // The saved zip is the one to attach: no second one is asked for.
    await user.click(screen.getByRole('button', { name: 'Report on GitHub' }))
    await waitFor(() => expect(diag.diagnosticsOpenBugReport).toHaveBeenCalledOnce())
    expect(saveReportBundle).toHaveBeenCalledOnce()
  })
})
