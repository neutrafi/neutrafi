import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { SoundPage } from './SoundPage'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'

describe('SoundPage EQ load error', () => {
  it('blocks the EQ editor and retries the load', async () => {
    const user = userEvent.setup()
    const onRetryEqLoad = vi.fn()
    const props = {
      view: 'eq',
      onViewChange: vi.fn(),
      targetPreset: 'preference',
      targetValues: DEFAULT_TARGET_VALUES,
      targetPoints: [],
      targetDirty: false,
      profileName: 'Studio room',
      onTargetPreset: vi.fn(),
      onTargetValues: vi.fn(),
      onSaveTarget: vi.fn(),
      eqLoadError: 'backend unavailable',
      onRetryEqLoad,
    } as unknown as ComponentProps<typeof SoundPage>
    render(
      <AppearanceProvider>
        <CorrectionProvider enabled onEnabledChange={() => {}}>
          <SoundPage {...props} />
        </CorrectionProvider>
      </AppearanceProvider>,
    )

    expect(screen.getByRole('alert')).toHaveTextContent('backend unavailable')
    expect(screen.queryByTestId('eq-workspace')).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(onRetryEqLoad).toHaveBeenCalledTimes(1)
  })
})
