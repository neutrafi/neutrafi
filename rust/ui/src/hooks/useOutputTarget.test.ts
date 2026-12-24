import { act, renderHook, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import type { OutputView } from '@/hooks/useOutputView'
import { newSound } from '@/lib/outputView'
import * as soundsApi from '@/lib/soundsApi'
import { useOutputTarget } from './useOutputTarget'

it('shows a refused target on its own output only', async () => {
  const adopt = vi.fn()
  const view = (id: string) =>
    ({ shown: { id, name: id, sound: newSound() }, adopt }) as unknown as OutputView
  const save = vi
    .spyOn(soundsApi, 'setOutputTarget')
    .mockRejectedValueOnce(new Error('disk full'))
    .mockResolvedValue({ playing: null, sounds: {} })
  const { result, rerender } = renderHook(({ id }) => useOutputTarget(view(id)), {
    initialProps: { id: 'speakers' },
  })
  act(() => result.current.choosePreset('preference'))
  await waitFor(() => expect(result.current.error).toBe('disk full'))

  rerender({ id: 'headphones' })
  expect(result.current.error).toBeNull()
  act(() => result.current.choosePreset('preference'))
  await waitFor(() => expect(save).toHaveBeenCalledTimes(2))

  rerender({ id: 'speakers' })
  expect(result.current.error).toBe('disk full')
  act(() => result.current.choosePreset('preference'))
  await waitFor(() => expect(result.current.error).toBeNull())
})
