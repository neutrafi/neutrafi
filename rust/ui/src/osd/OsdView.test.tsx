import { act, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getVolume, subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import { OsdView, barFill } from './OsdView'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  getVolume: vi.fn(),
  subscribeVolumeChanges: vi.fn(),
}))

const change = (overrides: Partial<VolumeChange> = {}): VolumeChange => ({
  level: 0.5,
  muted: false,
  path: 'hardware',
  deviceName: 'Studio Display',
  ...overrides,
})

function fill(): string {
  return screen.getByTestId('osd-fill').style.transform
}

describe('OsdView', () => {
  let emit: (next: VolumeChange) => void = () => {}

  beforeEach(() => {
    vi.mocked(getVolume).mockReset().mockResolvedValue(null)
    vi.mocked(subscribeVolumeChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emit = onChange
        return () => {}
      })
  })

  it('fills the bar continuously so 1 % steps show', () => {
    expect(barFill(0, false)).toBe(0)
    expect(barFill(0.51, false)).toBe(0.51)
    expect(barFill(1.4, false)).toBe(1)
    expect(barFill(0.8, true)).toBe(0)
    expect(barFill(Number.NaN, false)).toBe(0)
  })

  it('renders nothing until a volume is known, then the current volume', async () => {
    vi.mocked(getVolume).mockResolvedValue(change({ level: 0.25, path: 'usb' }))
    const { container } = render(<OsdView />)
    expect(container).toBeEmptyDOMElement()
    await waitFor(() => expect(screen.getByTestId('osd-percent')).toHaveTextContent('25'))
    expect(screen.getByTestId('osd-path')).toHaveTextContent('USB')
    expect(screen.getByTestId('osd-device')).toHaveTextContent('Studio Display')
    expect(fill()).toBe('scaleX(0.25)')
  })

  it('follows volume://changed, including mute and the software path', async () => {
    render(<OsdView initial={change()} />)
    expect(screen.getByRole('status')).toHaveAccessibleName('Volume 50 percent')
    await waitFor(() => expect(subscribeVolumeChanges).toHaveBeenCalled())

    act(() => emit(change({ level: 0.75, path: 'software', deviceName: null })))
    expect(screen.getByTestId('osd-percent')).toHaveTextContent('75')
    expect(screen.getByTestId('osd-path')).toHaveTextContent('Software')
    expect(screen.getByTestId('osd-device')).toHaveTextContent('Output')
    expect(fill()).toBe('scaleX(0.75)')

    act(() => emit(change({ muted: true })))
    expect(screen.getByTestId('osd-percent')).toHaveTextContent('Muted')
    expect(screen.getByRole('status')).toHaveAccessibleName('Volume muted')
    expect(fill()).toBe('scaleX(0)')
  })
})
