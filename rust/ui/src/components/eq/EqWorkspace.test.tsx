import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { EqWorkspace, type EqWorkspaceProps } from './EqWorkspace'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { defaultUiState } from '@/lib/eq'

function renderWorkspace(onReset = vi.fn()) {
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
})
