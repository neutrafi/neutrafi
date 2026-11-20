import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { save } from '@tauri-apps/plugin-dialog'
import * as diag from '@/lib/diagnosticsApi'
import { HardwareCheck } from '@/pages/settings/HardwareCheck'

// Desktop build: the report goes through the native Save panel instead of the
// text field that only the browser preview shows.
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  isTauri: true,
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn() }))

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsReportPath: vi.fn(async () => ({
    path: '/Users/tester/Documents/Neutrafi-hardware-check-20261120-100000',
  })),
  diagnosticsExportReport: vi.fn(async (path: string) => ({
    markdownPath: `${path}.md`,
    jsonPath: `${path}.json`,
    overall: 'incomplete',
  })),
}))

const SUGGESTED = '/Users/tester/Documents/Neutrafi-hardware-check-20261120-100000'

describe('HardwareCheck report in the desktop app', () => {
  beforeEach(() => {
    vi.mocked(save).mockReset()
    vi.mocked(diag.diagnosticsExportReport).mockClear()
  })

  it('offers the Save panel with the dated default name and writes the chosen stem', async () => {
    const user = userEvent.setup()
    vi.mocked(save).mockResolvedValue('/Users/tester/Desktop/my-check.md')
    render(<HardwareCheck />)

    await waitFor(() => expect(diag.diagnosticsReportPath).toHaveBeenCalled())
    expect(screen.queryByRole('textbox', { name: 'Report path' })).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Export report…' }))

    await waitFor(() =>
      expect(save).toHaveBeenCalledWith(
        expect.objectContaining({
          defaultPath: `${SUGGESTED}.md`,
          filters: [{ name: 'Markdown report', extensions: ['md'] }],
        }),
      ),
    )
    await waitFor(() =>
      expect(diag.diagnosticsExportReport).toHaveBeenCalledWith(
        '/Users/tester/Desktop/my-check.md',
        expect.any(Array),
      ),
    )
    expect(await screen.findByTestId('report-exported')).toHaveTextContent(
      '/Users/tester/Desktop/my-check.md.json',
    )
  })

  it('writes nothing when the Save panel is cancelled', async () => {
    const user = userEvent.setup()
    vi.mocked(save).mockResolvedValue(null)
    render(<HardwareCheck />)
    await waitFor(() => expect(diag.diagnosticsReportPath).toHaveBeenCalled())

    await user.click(screen.getByRole('button', { name: 'Export report…' }))

    await waitFor(() => expect(save).toHaveBeenCalled())
    expect(diag.diagnosticsExportReport).not.toHaveBeenCalled()
    expect(screen.queryByTestId('report-exported')).not.toBeInTheDocument()
  })
})
