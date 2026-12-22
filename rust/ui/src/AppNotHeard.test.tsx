import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import App from './App'
import * as api from './lib/api'
import { defaultSettings } from './lib/eq'
import { resetMockBackend } from './lib/mock'

const notice = () => screen.findByTestId('not-heard-notice')

describe('The EQ and Target pages while their sound is not heard', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it.each([
    ['User EQ', 'your EQ is not heard'],
    ['Target', 'this target is not heard'],
  ])('%s says why, and one button brings the sound back', async (view, effect) => {
    await api.correctionSetEnabled(false)
    const user = userEvent.setup()
    render(<App />)
    await user.click(await screen.findByRole('tab', { name: 'EQ' }))
    await user.click(await screen.findByRole('button', { name: view }))
    await waitFor(async () =>
      expect(await notice()).toHaveTextContent(`Correction is off, so ${effect}`),
    )
    await user.click(within(await notice()).getByRole('button', { name: 'Turn Correction on' }))
    await waitFor(async () => expect((await api.getCorrection()).settings.enabled).toBe(true))

    // The button starts system audio too: nothing is heard without it.
    await waitFor(() => expect(screen.queryByTestId('not-heard-notice')).not.toBeInTheDocument())
    expect((await api.audioStatus()).running).toBe(true)
  })

  it('names a latched bypass, and keeps an edit made while nothing is heard', async () => {
    await api.startAudio()
    await api.correctionSetBypass(true)
    const user = userEvent.setup()
    render(<App />)
    await user.click(await screen.findByRole('tab', { name: 'EQ' }))
    expect(await notice()).toHaveTextContent('Bypass is on, so your EQ is not heard')

    const settings = defaultSettings()
    settings.preampDb = -4
    await act(async () => {
      await api.setSettings(settings)
    })
    await user.click(within(await notice()).getByRole('button', { name: 'End bypass' }))
    await waitFor(() => expect(screen.queryByTestId('not-heard-notice')).not.toBeInTheDocument())
    expect((await api.getState()).settings.preampDb).toBe(-4)
  })
})
