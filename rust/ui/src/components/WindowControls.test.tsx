import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { WindowControls } from './WindowControls'

const state = vi.hoisted(() => ({ isTauri: true }))

const api = vi.hoisted(() => ({
  call: vi.fn(async () => 0),
  subscribe: vi.fn(async () => () => {}),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  call: api.call,
  subscribe: api.subscribe,
  get isTauri() {
    return state.isTauri
  },
}))

const chromeApi = vi.hoisted(() => ({
  getWindowChromeState: vi.fn(),
  subscribeWindowChrome: vi.fn(async () => () => {}),
}))

vi.mock('@/lib/windowChromeApi', () => chromeApi)

const windowApiMock = vi.hoisted(() => ({
  minimize: vi.fn(async () => {}),
  toggleMaximize: vi.fn(async () => {}),
  close: vi.fn(async () => {}),
  isMaximized: vi.fn(async () => false),
  isFocused: vi.fn(async () => true),
  onResized: vi.fn(async () => () => {}),
  onFocusChanged: vi.fn(async () => () => {}),
}))

const getCurrentWindow = vi.hoisted(() => vi.fn(() => windowApiMock))

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow }))

function stateFor(
  left: Array<'minimize' | 'maximize' | 'close'>,
  right: Array<'minimize' | 'maximize' | 'close'>,
) {
  return { title_bar: 'neutrafi' as const, policy: 'auto' as const, left, right }
}

function setup(os: 'win' | 'linux' | 'mac', search = '') {
  document.documentElement.dataset.os = os
  document.documentElement.dataset.view = 'main'
  window.history.replaceState({}, '', search || '/')
}

async function renderControls() {
  render(<WindowControls />)
  await waitFor(() => expect(chromeApi.getWindowChromeState).toHaveBeenCalled())
}

describe('WindowControls', () => {
  beforeEach(() => {
    state.isTauri = true
    chromeApi.getWindowChromeState.mockReset()
    chromeApi.getWindowChromeState.mockResolvedValue(
      stateFor([], ['minimize', 'maximize', 'close']),
    )
    windowApiMock.minimize.mockClear()
    windowApiMock.toggleMaximize.mockClear()
    windowApiMock.close.mockClear()
    windowApiMock.isMaximized.mockReset()
    windowApiMock.isMaximized.mockResolvedValue(false)
    windowApiMock.isFocused.mockReset()
    windowApiMock.isFocused.mockResolvedValue(true)
    windowApiMock.onResized.mockReset()
    windowApiMock.onResized.mockResolvedValue(() => {})
    windowApiMock.onFocusChanged.mockReset()
    windowApiMock.onFocusChanged.mockResolvedValue(() => {})
    getCurrentWindow.mockClear()
    api.call.mockClear()
    api.subscribe.mockClear()
    setup('win')
  })

  afterEach(() => {
    cleanup()
    delete document.documentElement.dataset.os
    delete document.documentElement.dataset.view
    delete document.documentElement.dataset.frame
    delete document.documentElement.dataset.windowFocused
    delete document.documentElement.dataset.windowMaximized
    document.documentElement.style.removeProperty('--nf-titlebar-inset-left')
    document.documentElement.style.removeProperty('--nf-titlebar-inset-right')
    window.history.replaceState({}, '', '/')
  })

  it('renders minimise, maximise and close on the right on Windows', async () => {
    await renderControls()
    const buttons = await screen.findAllByRole('button')
    expect(buttons.map((button) => button.getAttribute('data-window-control'))).toEqual([
      'minimize',
      'maximize',
      'close',
    ])
    expect(buttons.map((button) => button.getAttribute('aria-label'))).toEqual([
      'Minimize',
      'Maximize',
      'Close',
    ])
    expect(buttons.every((button) => button.getAttribute('tabindex') === '-1')).toBe(true)
    expect(document.querySelector('.nf-window-control-group[data-side="left"]')).toBeNull()
    expect(document.querySelector('.nf-window-control-group[data-side="right"]')).not.toBeNull()
    expect(document.documentElement.dataset.frame).toBe('win')
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-left')).toBe('16px')
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-right')).toBe(
      '150px',
    )
  })

  it('renders the Linux round buttons on the right by default', async () => {
    setup('linux')
    await renderControls()
    expect(await screen.findAllByRole('button')).toHaveLength(3)
    expect(document.documentElement.dataset.frame).toBe('linux')
    expect(document.querySelector('.nf-window-controls[data-frame="linux"]')).not.toBeNull()
  })

  it('follows sides, buttons and none for left, right, both sides, close only and no buttons', async () => {
    cleanup()
    chromeApi.getWindowChromeState.mockResolvedValue(
      stateFor(['close', 'minimize', 'maximize'], []),
    )
    await renderControls()
    expect(
      screen.getAllByRole('button').map((button) => button.getAttribute('data-window-control')),
    ).toEqual(['close', 'minimize', 'maximize'])
    expect(document.querySelector('.nf-window-control-group[data-side="left"]')).not.toBeNull()
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-left')).toBe(
      '150px',
    )

    cleanup()
    chromeApi.getWindowChromeState.mockResolvedValue(stateFor([], ['close']))
    await renderControls()
    expect(screen.getAllByRole('button').map((b) => b.getAttribute('data-window-control'))).toEqual(
      ['close'],
    )

    cleanup()
    chromeApi.getWindowChromeState.mockResolvedValue(stateFor(['close'], ['minimize', 'maximize']))
    await renderControls()
    const bySide = Array.from(document.querySelectorAll('.nf-window-control-group')).map(
      (group) => [
        group.getAttribute('data-side'),
        Array.from(group.querySelectorAll('button')).map((button) =>
          button.getAttribute('data-window-control'),
        ),
      ],
    )
    expect(bySide).toEqual([
      ['left', ['close']],
      ['right', ['minimize', 'maximize']],
    ])

    cleanup()
    chromeApi.getWindowChromeState.mockResolvedValue(stateFor([], []))
    await renderControls()
    expect(screen.queryAllByRole('button')).toHaveLength(0)
    expect(document.documentElement.dataset.frame).toBe('win')
  })

  it('renders nothing on macOS and in the plain browser preview', async () => {
    setup('mac')
    await renderControls()
    expect(screen.queryByRole('button')).toBeNull()
    expect(chromeApi.getWindowChromeState).toHaveBeenCalled()
    expect(document.documentElement.dataset.frame).toBeUndefined()
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-left')).toBe('20px')
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-right')).toBe(
      '96px',
    )

    cleanup()
    state.isTauri = false
    setup('linux')
    render(<WindowControls />)
    expect(screen.queryByRole('button')).toBeNull()
  })

  it('reserves the side with the buttons on macOS and clears both for the system title bar', async () => {
    setup('mac')
    chromeApi.getWindowChromeState.mockResolvedValue(
      stateFor(['close', 'minimize', 'maximize'], []),
    )
    await renderControls()
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-left')).toBe('96px')
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-right')).toBe(
      '20px',
    )

    cleanup()
    chromeApi.getWindowChromeState.mockResolvedValue({
      title_bar: 'system' as const,
      policy: 'left' as const,
      left: [],
      right: [],
    })
    await renderControls()
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-left')).toBe('20px')
    expect(document.documentElement.style.getPropertyValue('--nf-titlebar-inset-right')).toBe(
      '20px',
    )
  })

  it('shows the preview frame from ?frame= with buttons that do nothing', () => {
    state.isTauri = false
    setup('linux', '/?frame=win')
    render(<WindowControls />)
    const buttons = screen.getAllByRole('button')
    expect(buttons).toHaveLength(3)
    fireEvent.click(buttons[0])
    fireEvent.click(buttons[1])
    fireEvent.click(buttons[2])
    expect(getCurrentWindow).not.toHaveBeenCalled()
    expect(windowApiMock.minimize).not.toHaveBeenCalled()
    expect(windowApiMock.toggleMaximize).not.toHaveBeenCalled()
    expect(windowApiMock.close).not.toHaveBeenCalled()
    expect(document.documentElement.dataset.frame).toBe('win')
  })

  it('switches the maximise button label between Maximize and Restore', async () => {
    let resizeHandler: (() => void) | null = null
    windowApiMock.isMaximized.mockResolvedValue(true)
    windowApiMock.onResized.mockImplementation((async (handler: () => void) => {
      resizeHandler = handler
      return () => {}
    }) as never)
    await renderControls()
    const maximize = await screen.findByRole('button', { name: 'Restore' })
    expect(maximize).toHaveAttribute('title', 'Restore')

    windowApiMock.isMaximized.mockResolvedValue(false)
    await act(async () => {
      resizeHandler?.()
      await Promise.resolve()
    })
    await waitFor(() => expect(screen.getByRole('button', { name: 'Maximize' })).toBeTruthy())
  })

  it('calls minimize, toggleMaximize and close on the current window', async () => {
    await renderControls()
    fireEvent.click(await screen.findByRole('button', { name: 'Minimize' }))
    expect(windowApiMock.minimize).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByRole('button', { name: 'Maximize' }))
    expect(windowApiMock.toggleMaximize).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByRole('button', { name: 'Close' }))
    expect(windowApiMock.close).toHaveBeenCalledTimes(1)
    expect(getCurrentWindow).toHaveBeenCalled()
  })

  /** Fire the desktop's tray notice event, as a first Close does. */
  async function desktopAsksForNotice() {
    await waitFor(() =>
      expect(api.subscribe).toHaveBeenCalledWith('window://close-notice', expect.any(Function)),
    )
    const calls = api.subscribe.mock.calls as unknown as Array<[string, () => void]>
    const [, handler] = calls.find(([event]) => event === 'window://close-notice') ?? []
    act(() => handler?.())
  }

  it('asks for the tray notice when the desktop reports a Close, then accepts or cancels it', async () => {
    await renderControls()
    const close = await screen.findByRole('button', { name: 'Close' })
    expect(close).toHaveAttribute('title', 'Close keeps Neutrafi running in the tray')

    fireEvent.click(close)
    expect(windowApiMock.close).toHaveBeenCalledTimes(1)
    await desktopAsksForNotice()
    expect(screen.getByRole('dialog')).toHaveTextContent('Neutrafi keeps running in the tray')
    expect(api.call).toHaveBeenCalledWith('tray_close_notice_seen')

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(api.call).not.toHaveBeenCalledWith('tray_close_notice_accept')

    await desktopAsksForNotice()
    fireEvent.click(screen.getByRole('button', { name: 'Hide to tray' }))
    expect(api.call).toHaveBeenCalledWith('tray_close_notice_accept')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('shows the notice on macOS, where the window has no in-app buttons, as the menu bar', async () => {
    setup('mac')
    render(<WindowControls />)
    await desktopAsksForNotice()
    expect(screen.getByRole('dialog')).toHaveTextContent('Neutrafi keeps running in the menu bar')
    expect(screen.getByRole('button', { name: 'Hide to menu bar' })).toBeInTheDocument()
  })
})
