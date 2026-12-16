import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { invokeReal } = vi.hoisted(() => ({ invokeReal: vi.fn() }))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  isTauri: true,
  invokeReal,
}))

import { resetAppIconCache } from '@/lib/appIconsApi'
import { AppIcon } from './AppIcon'

const ICON = 'data:image/png;base64,AAAA'

function renderIcon(identifier = 'com.example.player', initial = 'P') {
  return render(
    <AppIcon
      identifier={identifier}
      name="Player"
      color="#2F4A63"
      initial={initial}
      className="h-10 w-10 text-[15px]"
    />,
  )
}

beforeEach(() => {
  resetAppIconCache()
  invokeReal.mockReset()
})

describe('AppIcon', () => {
  it('shows the letter first and replaces it after the image loads', async () => {
    invokeReal.mockResolvedValue(ICON)
    const { container } = renderIcon()
    expect(screen.getByText('P')).toBeInTheDocument()
    expect(invokeReal).toHaveBeenCalledWith('app_icon', {
      identifier: 'com.example.player',
      name: 'Player',
    })

    await waitFor(() => expect(container.querySelector('img')).not.toBeNull())
    expect(screen.getByText('P')).toBeInTheDocument()
    const image = container.querySelector('img')
    expect(image).toHaveAttribute('alt', '')
    expect(image).toHaveAttribute('src', ICON)

    act(() => {
      fireEvent.load(image as HTMLImageElement)
    })
    expect(screen.queryByText('P')).not.toBeInTheDocument()
    expect(container.querySelector('.nf-app-icon')).toHaveAttribute('data-loaded', 'true')
    expect(container.querySelector('.nf-app-icon')).toHaveAttribute('aria-hidden', 'true')
  })

  it('keeps the letter when the image is broken', async () => {
    invokeReal.mockResolvedValue(ICON)
    const { container } = renderIcon()
    await waitFor(() => expect(container.querySelector('img')).not.toBeNull())
    act(() => {
      fireEvent.error(container.querySelector('img') as HTMLImageElement)
    })
    expect(screen.getByText('P')).toBeInTheDocument()
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelector('.nf-app-icon')).not.toHaveAttribute('data-loaded')
  })

  it('keeps the letter when there is no icon', async () => {
    invokeReal.mockResolvedValue(null)
    const { container } = renderIcon()
    await waitFor(() => expect(invokeReal).toHaveBeenCalledTimes(1))
    expect(screen.getByText('P')).toBeInTheDocument()
    expect(container.querySelector('img')).toBeNull()
  })

  it('asks once for two rows with the same identifier', async () => {
    invokeReal.mockResolvedValue(ICON)
    const { container } = render(
      <>
        <AppIcon identifier="com.example.player" name="Player" color="#111111" initial="P" />
        <AppIcon identifier="com.example.player" name="Player" color="#111111" initial="P" />
      </>,
    )
    await waitFor(() => expect(container.querySelectorAll('img')).toHaveLength(2))
    expect(invokeReal).toHaveBeenCalledTimes(1)
  })
})
