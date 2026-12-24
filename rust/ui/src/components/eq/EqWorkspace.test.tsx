import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EqWorkspace, type EqWorkspaceProps } from './EqWorkspace'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { defaultBand, defaultSettings, defaultUiState } from '@/lib/eq'
import type { EqLibraryEntry, GlobalEq } from '@/types'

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
    canUndo: false,
    canRedo: false,
    onUndo: vi.fn(),
    onRedo: vi.fn(),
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
    onLoadEntry: vi.fn(async () => {}),
    onEntry: vi.fn(async () => {}),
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
      onLoadEntry: vi.fn(async () => {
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
      snapshot: { ...defaultUiState(), entryId: savedEntry.id },
      onAudition: vi.fn(async (eq: unknown) => {
        if (eq !== null) throw new Error('audio is busy')
      }),
    })

    await screen.findByRole('heading', { name: 'Bright night' })
    await user.click(screen.getByRole('button', { name: /A · saved/ }))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not play that version: audio is busy',
    )
    expect(screen.getByRole('button', { name: /B · edits/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  it('shows B again after every edit made while A plays', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue([savedEntry])
    const onAudition = vi.fn(async () => {})
    const snapshot = { ...defaultUiState(), entryId: savedEntry.id }
    snapshot.settings.parametric.bands = [defaultBand()]
    renderWorkspace(vi.fn(), { onAudition, snapshot })
    await screen.findByRole('heading', { name: 'Bright night' })

    const saved = screen.getByRole('button', { name: /A · saved/ })
    const expectB = async () => {
      expect(saved).toHaveAttribute('aria-pressed', 'false')
      expect(onAudition).toHaveBeenLastCalledWith(null)
    }
    await user.click(saved)
    expect(saved).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: 'Add band' }))
    await expectB()

    await user.click(saved)
    await user.click(screen.getByRole('button', { name: /Remove band/ }))
    await expectB()

    await user.click(screen.getByRole('button', { name: 'Text' }))
    await user.type(screen.getByLabelText('Equalizer APO configuration'), 'Preamp: -3 dB')
    await user.click(saved)
    await user.click(screen.getByRole('button', { name: 'Apply APO' }))
    await expectB()
  })
})

describe('EqWorkspace library state', () => {
  const withBand = (gainDb: number): GlobalEq => {
    const eq = defaultSettings()
    eq.parametric.bands = [{ ...defaultBand(), gainDb }]
    return eq
  }

  it('opens on the entry the backend restored, saved or with unsaved edits', async () => {
    const entry = { ...savedEntry, eq: withBand(-9) }
    vi.mocked(api.eqLibraryList).mockResolvedValue([entry])
    const at = (settings: GlobalEq) => ({
      ...defaultUiState(),
      settings,
      stageCount: 1,
      entryId: entry.id,
    })
    renderWorkspace(vi.fn(), { snapshot: at(withBand(-9)) })
    await screen.findByRole('heading', { name: 'Bright night' })
    expect(screen.getByText(/1 band · Preamp .* · saved$/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
    expect(screen.getByText('1 stage · curve at 48 kHz')).toBeInTheDocument()
    cleanup()

    renderWorkspace(vi.fn(), { snapshot: at(withBand(-3)) })
    await screen.findByRole('heading', { name: 'Bright night' })
    expect(screen.getByText(/unsaved edits$/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled()
  })

  it('suggests and sets the preamp that the backend works out from every layer', async () => {
    const onPreamp = vi.fn()
    // A flat EQ: the boost is in the correction or the target.
    renderWorkspace(vi.fn(), {
      onPreamp,
      snapshot: { ...defaultUiState(), suggestedPreampDb: -4.2 },
    })
    expect(screen.getByText('Suggested −4.2 dB')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Auto' }))
    expect(onPreamp).toHaveBeenCalledWith(-4.2)
  })

  it('stops playing A when its entry is deleted', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue([savedEntry])
    vi.spyOn(api, 'eqLibraryDelete').mockResolvedValue(undefined)
    const onAudition = vi.fn(async () => {})
    const onEntry = vi.fn(async () => {})
    renderWorkspace(vi.fn(), {
      onAudition,
      onEntry,
      snapshot: { ...defaultUiState(), entryId: savedEntry.id },
    })
    await screen.findByRole('heading', { name: 'Bright night' })
    await user.click(screen.getByRole('button', { name: /A · saved/ }))
    await user.click(screen.getByRole('button', { name: /Bright night/, expanded: false }))
    await user.click(screen.getByRole('menuitem', { name: /Delete/ }))
    await user.click(screen.getByRole('button', { name: 'Delete' }))
    await waitFor(() => expect(onEntry).toHaveBeenCalledWith(null))
    expect(onAudition).toHaveBeenLastCalledWith(null)
  })

  it('ends the drop highlight when the file lands in the open import sheet', async () => {
    renderWorkspace()
    await userEvent.click(screen.getByRole('button', { name: 'Import…' }))
    const zone = screen.getByText('Drop an EQ file here')
    const dataTransfer = { types: ['Files'], files: [new File(['Preamp: -3 dB'], 'mine.txt')] }
    fireEvent.dragOver(zone, { dataTransfer })
    fireEvent.drop(zone, { dataTransfer })
    await screen.findByText(/mine\.txt/)
    expect(screen.getByTestId('eq-workspace')).not.toHaveClass('ring-2')
  })
})
