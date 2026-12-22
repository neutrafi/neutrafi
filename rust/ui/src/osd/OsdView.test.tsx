import { act, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getVolume,
  subscribeOsdFade,
  subscribeOsdNotice,
  subscribeVolumeChanges,
  type VolumeChange,
} from '@/lib/volumeApi'
import { OsdView, barFill, speakerWaves } from './OsdView'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  getVolume: vi.fn(),
  subscribeOsdFade: vi.fn(),
  subscribeOsdNotice: vi.fn(),
  subscribeVolumeChanges: vi.fn(),
}))

const change = (overrides: Partial<VolumeChange> = {}): VolumeChange => ({
  level: 0.5,
  muted: false,
  path: 'hardware',
  deviceName: 'Studio Display',
  adjustable: true,
  deviceId: 'out-main',
  ...overrides,
})

function fill(): string {
  return screen.queryByTestId('osd-fill')?.style.width ?? 'none'
}

describe('OsdView', () => {
  let emit: (next: VolumeChange) => void = () => {}
  let fade: () => void = () => {}
  let notify: (message: string) => void = () => {}

  beforeEach(() => {
    vi.mocked(getVolume).mockReset().mockResolvedValue(null)
    vi.mocked(subscribeOsdFade)
      .mockReset()
      .mockImplementation(async (onFade) => {
        fade = onFade
        return () => {}
      })
    vi.mocked(subscribeOsdNotice)
      .mockReset()
      .mockImplementation(async (onNotice) => {
        notify = onNotice
        return () => {}
      })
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

  it('draws one to three speaker waves by level, and the mute glyph when muted', () => {
    expect([0, 0.2, 0.5, 0.88, Number.NaN].map(speakerWaves)).toEqual([0, 1, 2, 3, 0])
    render(<OsdView initial={change({ level: 0.88 })} />)
    expect(screen.getByTestId('osd-icon')).toHaveAttribute('data-waves', '3')
    act(() => emit(change({ muted: true })))
    expect(screen.getByTestId('osd-icon')).toHaveAttribute('data-waves', 'muted')
  })

  it('renders nothing until a volume is known, then the current volume', async () => {
    vi.mocked(getVolume).mockResolvedValue(change({ level: 0.25, path: 'usb' }))
    const { container } = render(<OsdView />)
    expect(container).toBeEmptyDOMElement()
    await waitFor(() => expect(screen.getByTestId('osd-percent')).toHaveTextContent('25'))
    expect(screen.getByTestId('osd-path')).toHaveTextContent('USB')
    expect(screen.getByTestId('osd-device')).toHaveTextContent('Studio Display')
    expect(fill()).toBe('25%')
  })

  // The window ignores the pointer, so text that is cut off cannot be read.
  it('wraps a long device name instead of cutting it off', () => {
    const name = 'MacBook Air Speakers, Built-in Output Device Extended Name'
    render(<OsdView initial={change({ deviceName: name })} />)
    const device = screen.getByTestId('osd-device')
    expect(device).toHaveTextContent(name)
    expect(device).not.toHaveClass('truncate')
  })

  it('follows volume://changed, including mute and the software path', async () => {
    render(<OsdView initial={change()} />)
    expect(screen.getByRole('status')).toHaveAccessibleName('Volume 50 percent')
    await waitFor(() => expect(subscribeVolumeChanges).toHaveBeenCalled())

    act(() => emit(change({ level: 0.75, path: 'software', deviceName: null })))
    expect(screen.getByTestId('osd-percent')).toHaveTextContent('75')
    expect(screen.getByTestId('osd-path')).toHaveTextContent('Software')
    expect(screen.getByTestId('osd-device')).toHaveTextContent('Output')
    expect(fill()).toBe('75%')

    act(() => emit(change({ muted: true })))
    expect(screen.getByTestId('osd-percent')).toHaveTextContent('Muted')
    expect(screen.getByRole('status')).toHaveAccessibleName('Volume muted')
    expect(fill()).toBe('none')
  })

  it('shows a failed key or shortcut in place of the volume until the next change', async () => {
    render(<OsdView initial={change()} />)
    await waitFor(() => expect(subscribeOsdNotice).toHaveBeenCalled())
    act(() => notify('No output device is available.'))
    const text = screen.getByText('No output device is available.')
    expect(screen.getByTestId('osd-notice')).toContainElement(text)
    expect(text).not.toHaveClass('truncate')
    expect(screen.queryByTestId('osd-percent')).toBeNull()

    act(() => emit(change({ level: 0.4 })))
    expect(screen.queryByTestId('osd-notice')).toBeNull()
    expect(screen.getByTestId('osd-percent')).toHaveTextContent('40')
  })

  it('fades out on the backend fade event and returns to full on a new volume change', async () => {
    render(<OsdView initial={change()} />)
    await waitFor(() => expect(subscribeOsdFade).toHaveBeenCalled())
    const status = screen.getByRole('status')
    expect(status).not.toHaveClass('opacity-0')

    act(() => fade())
    expect(status).toHaveClass('opacity-0')

    act(() => emit(change({ level: 0.6 })))
    expect(status).not.toHaveClass('opacity-0')
  })
})
