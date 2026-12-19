import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EqWorkspace, type EqWorkspaceProps } from './EqWorkspace'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { defaultSettings, defaultUiState } from '@/lib/eq'
import type { EqLibraryEntry } from '@/types'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  eqLibraryList: vi.fn(),
}))

const savedEntry: EqLibraryEntry = {
  id: 'eq-1',
  name: 'Bright night',
  kind: 'my',
  createdAtMs: 0,
  updatedAtMs: 0,
  eq: defaultSettings(),
}

beforeEach(() => {
  vi.mocked(api.eqLibraryList).mockResolvedValue([])
})

function renderWorkspace(onReset = vi.fn(), overrides: Partial<EqWorkspaceProps> = {}) {
  const props = {
    snapshot: defaultUiState(),
    busy: false,
    onReset,
    onPreamp: vi.fn(),
    onGraphicBand: vi.fn(),
    onBand: vi.fn(),
    onPreviewBand: vi.fn(),
    onCommitBands: vi.fn(),
    onAddBand: vi.fn(),
    onRemoveBand: vi.fn(),
    onApplyApo: vi.fn(async () => {}),
    onExportApo: vi.fn(async () => ''),
    onLoadSettings: vi.fn(async () => {}),
    onAudition: vi.fn(async () => {}),
    onSaveHeadphoneProfile: vi.fn(async () => ({})),
    targetPreset: 'preference',
    onTarget: vi.fn(),
    ...overrides,
  } as unknown as EqWorkspaceProps
  render(
    <AppearanceProvider>
      <EqWorkspace {...props} />
    </AppearanceProvider>,
  )
  return onReset
}

describe('EqWorkspace reset', () => {
  it('asks before it resets the EQ to flat', async () => {
    const user = userEvent.setup()
    const onReset = renderWorkspace()

    await user.click(screen.getByRole('button', { name: 'Reset' }))
    expect(onReset).not.toHaveBeenCalled()
    expect(screen.getByRole('group', { name: 'Confirm reset' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('group', { name: 'Confirm reset' })).not.toBeInTheDocument()
    expect(onReset).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Reset' }))
    await user.click(screen.getByRole('button', { name: 'Reset to flat' }))
    expect(onReset).toHaveBeenCalledTimes(1)
  })

  it('keeps the previous EQ selected when a library entry fails to load', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue([savedEntry])
    renderWorkspace(vi.fn(), {
      onLoadSettings: vi.fn(async () => {
        throw new Error('engine refused the EQ')
      }),
    })

    await user.click((await screen.findAllByRole('button', { name: /Bright night/ }))[0])

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not load Bright night: engine refused the EQ',
    )
    expect(screen.getByRole('heading', { name: 'Untitled EQ' })).toBeInTheDocument()
  })

  it('shows why a saved version could not be played and reverts to edits', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue([savedEntry])
    renderWorkspace(vi.fn(), {
      onAudition: vi.fn(async (eq: unknown) => {
        if (eq !== null) throw new Error('audio is busy')
      }),
    })

    await user.click((await screen.findAllByRole('button', { name: /Bright night/ }))[0])
    await user.click(screen.getByRole('button', { name: /A · saved/ }))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not play that version: audio is busy',
    )
    expect(screen.getByRole('button', { name: /B · edits/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })
})
