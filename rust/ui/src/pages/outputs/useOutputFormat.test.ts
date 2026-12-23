import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getOutputFormat, type OutputFormat } from '@/lib/outputsApi'
import { useOutputFormat } from './useOutputFormat'

vi.mock('@/lib/outputsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/outputsApi')>()),
  getOutputFormat: vi.fn(),
}))

const format = (bitDepth: number) => ({ bitDepth }) as OutputFormat

describe('useOutputFormat', () => {
  beforeEach(() => vi.mocked(getOutputFormat).mockReset())

  it('never shows the previous output format after a switch', async () => {
    vi.mocked(getOutputFormat).mockResolvedValueOnce(format(24))
    const hook = renderHook(({ id }) => useOutputFormat(id, 48_000), {
      initialProps: { id: 'usb' },
    })
    await waitFor(() => expect(hook.result.current.format?.bitDepth).toBe(24))

    vi.mocked(getOutputFormat).mockRejectedValueOnce(new Error('That output is not connected.'))
    hook.rerender({ id: 'hdmi' })
    expect(hook.result.current.format).toBeNull()
    await waitFor(() => expect(hook.result.current.error).toBe('That output is not connected.'))
    expect(hook.result.current.format).toBeNull()
  })

  it('drops a write answer that arrives after a switch', async () => {
    vi.mocked(getOutputFormat).mockImplementation((id) =>
      Promise.resolve(format(id === 'usb' ? 24 : 16)),
    )
    const hook = renderHook(({ id }) => useOutputFormat(id, 48_000), {
      initialProps: { id: 'usb' },
    })
    await waitFor(() => expect(hook.result.current.format?.bitDepth).toBe(24))
    let answer: (next: OutputFormat) => void = () => {}
    const write = hook.result.current.apply(new Promise((resolve) => (answer = resolve)))
    hook.rerender({ id: 'hdmi' })
    await waitFor(() => expect(hook.result.current.format?.bitDepth).toBe(16))
    await act(async () => {
      answer(format(32))
      await write
    })
    expect(hook.result.current.format?.bitDepth).toBe(16)
  })

  it('reads again when the window gets the focus', async () => {
    vi.mocked(getOutputFormat).mockResolvedValueOnce(format(24))
    const hook = renderHook(() => useOutputFormat('usb', 48_000))
    await waitFor(() => expect(hook.result.current.format?.bitDepth).toBe(24))
    vi.mocked(getOutputFormat).mockResolvedValueOnce(format(16))
    window.dispatchEvent(new Event('focus'))
    await waitFor(() => expect(hook.result.current.format?.bitDepth).toBe(16))
  })
})
