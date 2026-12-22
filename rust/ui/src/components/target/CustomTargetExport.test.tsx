import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import { save } from '@tauri-apps/plugin-dialog'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { DEFAULT_ROOM_TARGET } from '@/lib/roomTargets'
import { CustomTargetEditor } from './CustomTargetEditor'

// The desktop app: its web view cancels a browser download on macOS.
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  isTauri: true,
  targetExportFile: vi.fn(async () => undefined),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn() }))

beforeEach(() => {
  vi.mocked(save).mockReset()
  vi.mocked(api.targetExportFile).mockClear()
})

async function pressExport() {
  render(
    <AppearanceProvider>
      <CustomTargetEditor
        base={DEFAULT_ROOM_TARGET}
        baseName="Living-room warm"
        initialName="Den"
        onSave={async () => {}}
        onCancel={() => {}}
      />
    </AppearanceProvider>,
  )
  await screen.findAllByTestId('custom-target-point')
  await userEvent.click(screen.getByRole('button', { name: 'Export' }))
}

it('exports a custom target through the Save panel in the desktop app', async () => {
  vi.mocked(save).mockResolvedValue('/home/tester/den.txt')
  await pressExport()
  await waitFor(() =>
    expect(api.targetExportFile).toHaveBeenCalledWith(
      { points: expect.any(Array) },
      '/home/tester/den.txt',
    ),
  )
  expect(save).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: 'Den.txt' }))
})

it('says so when the file cannot be written', async () => {
  vi.mocked(save).mockResolvedValue('/read-only/den.txt')
  vi.mocked(api.targetExportFile).mockRejectedValueOnce(new Error('could not write the file'))
  await pressExport()
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Could not export: could not write the file',
  )
})
