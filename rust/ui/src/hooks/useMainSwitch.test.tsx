import { act, renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { CorrectionProvider, useCorrectionStage } from './useCorrection'
import { useMainSwitch } from './useMainSwitch'

function Window({ children }: { children: ReactNode }) {
  const { snapshot, setEnabled } = useCorrectionStage()
  if (!snapshot) return null
  return (
    <CorrectionProvider enabled={snapshot.settings.enabled} onEnabledChange={setEnabled}>
      {children}
    </CorrectionProvider>
  )
}

describe('useMainSwitch', () => {
  beforeEach(() => resetMockBackend())

  it('starts audio only after the switch is on', async () => {
    await api.correctionSetEnabled(false)
    const refused = vi
      .spyOn(api, 'correctionSetEnabled')
      .mockRejectedValueOnce(new Error('the audio engine is busy'))
    const { result } = renderHook(() => useMainSwitch(), { wrapper: Window })
    await waitFor(() => expect(result.current?.perms).toBeTruthy())

    await act(() => result.current.turn(true))
    expect((await api.audioStatus()).running).toBe(false)

    await act(() => result.current.turn(true))
    expect((await api.audioStatus()).running).toBe(true)
    refused.mockRestore()
  })
})
