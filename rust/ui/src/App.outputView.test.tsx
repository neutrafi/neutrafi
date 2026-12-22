import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import * as api from './lib/api'
import { resetMockBackend, resetOutputsMock } from './lib/mock'
import { getOutputsState } from './lib/outputsApi'
import { outputSounds } from './lib/soundsApi'

/** What the desktop calls when an output appears, goes, or becomes the default. */
const devices = vi.hoisted(() => ({ listeners: new Set<() => void>() }))

vi.mock('@/lib/outputsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/outputsApi')>()),
  subscribeDeviceChanges: async (listener: () => void) => {
    devices.listeners.add(listener)
    return () => devices.listeners.delete(listener)
  },
}))

const HDMI = 'HDMI Display Audio'

const chip = () => screen.getByTestId('profile-chip')
const row = (name: RegExp) => screen.findByRole('menuitemradio', { name })

/** Open the app on Main Output, then show the HDMI output from the menu. */
async function viewHdmi() {
  const user = userEvent.setup()
  render(<App />)
  await waitFor(() => expect(chip()).toHaveTextContent('Main Output'))
  await user.click(chip())
  await user.click(await row(/^HDMI/))
  await waitFor(() => expect(chip()).toHaveTextContent(HDMI))
  return user
}

async function openTab(user: ReturnType<typeof userEvent.setup>, name: string) {
  await user.click(screen.getByRole('tab', { name }))
}

describe('viewing an output while another plays', () => {
  beforeEach(() => {
    devices.listeners.clear()
    resetMockBackend()
    resetOutputsMock('mac', 'default')
  })

  it('shows the output on Home, Calibrate and EQ, and changes nothing you hear', async () => {
    const user = await viewHdmi()
    const notice = () => screen.getByTestId('viewed-output-notice')
    expect(notice()).toHaveTextContent(`You are editing ${HDMI}. Sound plays on Main Output.`)
    expect((await outputSounds()).playing).toBe('out-main')
    expect((await api.profileList()).activeId).toBe('studio-room')
    expect(chip()).toHaveTextContent('Flat')

    await openTab(user, 'Calibrate')
    expect(notice()).toBeInTheDocument()
    await openTab(user, 'Outputs')
    expect(screen.queryByTestId('viewed-output-notice')).not.toBeInTheDocument()
    await openTab(user, 'EQ')
    await user.click(screen.getByRole('button', { name: 'Back to Main Output' }))
    expect(screen.queryByTestId('viewed-output-notice')).not.toBeInTheDocument()
    expect(chip()).toHaveTextContent('Studio room')
  })

  it('saves its EQ, target and correction to it, and leaves the playing output alone', async () => {
    const user = await viewHdmi()
    const before = (await outputSounds()).sounds['out-main']

    await openTab(user, 'EQ')
    await user.click(await screen.findByRole('button', { name: 'Add band' }))
    await user.click(screen.getByRole('button', { name: 'Target' }))
    await user.click(await screen.findByRole('button', { name: /^Bass-forward/ }))
    await user.click(chip())
    await user.click(await row(/^Studio room/))

    await waitFor(async () => {
      const { playing, sounds } = await outputSounds()
      expect(playing).toBe('out-main')
      expect(sounds['out-hdmi']).toMatchObject({
        correction: 'studio-room',
        target: { preset: 'bassForward' },
      })
      expect(sounds['out-hdmi'].eq.parametric.bands).toHaveLength(1)
      expect(sounds['out-main']).toEqual(before)
    })
  })

  it('blocks Compare on an output that does not play and names the one that does', async () => {
    const user = await viewHdmi()
    await openTab(user, 'EQ')
    expect(
      await screen.findByText('A and B can be compared on the output that plays, Main Output.'),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'A · saved' })).toBeDisabled()
  })

  it('plays it with Listen here, and follows it from then on', async () => {
    const user = userEvent.setup()
    render(<App />)
    await waitFor(() => expect(chip()).toHaveTextContent('Main Output'))
    await user.click(chip())
    await user.click(await screen.findByRole('menuitem', { name: `Listen here: ${HDMI}` }))
    await waitFor(() => expect(chip()).toHaveTextContent(HDMI))
    expect((await outputSounds()).playing).toBe('out-hdmi')
    expect(screen.queryByTestId('viewed-output-notice')).not.toBeInTheDocument()
  })

  it('keeps showing and editing an output that is unplugged', async () => {
    const user = userEvent.setup()
    render(<App />)
    await waitFor(() => expect(chip()).toHaveTextContent('Main Output'))
    await user.click(chip())
    await user.click(await screen.findByRole('menuitem', { name: `Listen here: ${HDMI}` }))
    await waitFor(() => expect(chip()).toHaveTextContent(HDMI))
    await user.click(chip())
    await user.click(await row(/^Main Output/))

    // Main Output goes away and the built-in speakers take over.
    await act(async () => {
      resetOutputsMock('mac', 'missing')
      devices.listeners.forEach((listener) => listener())
    })
    await waitFor(() =>
      expect(screen.getByTestId('viewed-output-notice')).toHaveTextContent(
        'You are editing Main Output. Sound plays on MacBook Pro Speakers.',
      ),
    )
    await user.click(chip())
    const gone = await row(/^Main Output/)
    expect(gone.parentElement).toHaveTextContent('Not connected')
    expect(
      screen.queryByRole('menuitem', { name: 'Listen here: Main Output' }),
    ).not.toBeInTheDocument()
    await user.keyboard('{Escape}')

    await openTab(user, 'EQ')
    await user.click(await screen.findByRole('button', { name: 'Add band' }))
    await waitFor(async () =>
      expect((await outputSounds()).sounds['out-main'].eq.parametric.bands).toHaveLength(1),
    )
  })

  it('follows the output that takes over when the playing one is unplugged', async () => {
    render(<App />)
    await waitFor(() => expect(chip()).toHaveTextContent('Main Output'))
    await act(async () => {
      resetOutputsMock('mac', 'missing')
      devices.listeners.forEach((listener) => listener())
    })
    await waitFor(() => expect(chip()).toHaveTextContent('MacBook Pro Speakers'))
    expect(screen.queryByTestId('viewed-output-notice')).not.toBeInTheDocument()
  })

  it('opens and names no output when there is none', async () => {
    const { devices: all } = await getOutputsState()
    expect(all.length).toBeGreaterThan(0)
    resetOutputsMock('mac', 'empty')
    render(<App />)
    expect(await screen.findByRole('heading', { name: 'Home' })).toBeInTheDocument()
    await waitFor(() => expect(chip()).toBeEnabled())
    expect(screen.queryByTestId('viewed-output-notice')).not.toBeInTheDocument()
  })
})
