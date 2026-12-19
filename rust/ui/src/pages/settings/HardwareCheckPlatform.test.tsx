import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as diag from '@/lib/diagnosticsApi'
import type { useHostPermissions } from '@/hooks/useHostPermissions'
import { HardwareCheck } from '@/pages/settings/HardwareCheck'

// Linux: the Core Audio checks are not available and must not look like failures.
vi.mock('@/hooks/useHostPermissions', () => ({
  useHostPermissions: (): ReturnType<typeof useHostPermissions> =>
    ({ platform: 'linux', microphone: 'unsupported', systemAudio: 'unsupported' }) as never,
}))

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsReportPath: vi.fn(async () => ({ path: '~/Documents/Neutrafi-report-x.zip' })),
  diagnosticsExportReport: vi.fn(async (path: string) => ({
    path,
    overall: 'incomplete',
    leftOut: [],
  })),
}))

describe('HardwareCheck off macOS', () => {
  beforeEach(() => {
    vi.mocked(diag.diagnosticsExportReport).mockClear()
  })

  it('marks the Core Audio checks as not available and disables their buttons', async () => {
    render(<HardwareCheck />)

    expect(await screen.findByRole('heading', { name: 'Sweep playback' })).toBeInTheDocument()
    for (const id of ['sweep', 'loopback']) {
      const card = screen.getByTestId(`check-${id}`)
      expect(within(card).getByTestId('check-status')).toHaveTextContent('Not available')
    }
    expect(screen.getByRole('button', { name: 'Play left' })).toBeDisabled()
    expect(screen.getAllByRole('note').length).toBeGreaterThan(0)
  })

  it('exports the Core Audio checks as skipped with a platform reason', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await waitFor(() => expect(diag.diagnosticsReportPath).toHaveBeenCalled())

    await user.click(screen.getByRole('button', { name: 'Export report…' }))

    await waitFor(() => expect(diag.diagnosticsExportReport).toHaveBeenCalled())
    const checks = vi.mocked(diag.diagnosticsExportReport).mock.calls[0][1]
    const sweep = checks.find((check) => check.id === 'sweep')
    expect(sweep?.status).toBe('skipped')
    expect(sweep?.summary).toContain('Not available on this system')
  })
})
