import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import { usePhone } from './usePhone'

const paired = (id: string) => ({
  id,
  label: id,
  pairedAt: '2026-01-01T00:00:00Z',
  connected: true,
})

describe('usePhone', () => {
  beforeEach(() => resetMockBackend())

  it('names the phone that measures, and none when several could', async () => {
    mockState.remoteDevices = [paired('a')]
    const only = renderHook(() => usePhone(undefined))
    await waitFor(() => expect(only.result.current.phone?.id).toBe('a'))

    mockState.remoteDevices = [paired('a'), paired('b')]
    const known = renderHook(({ id }: { id?: string }) => usePhone(id), {
      initialProps: { id: 'b' as string | undefined },
    })
    await waitFor(() => expect(known.result.current.phone?.id).toBe('b'))
    known.rerender({ id: undefined })
    expect(known.result.current.phone).toBeNull()
  })
})
