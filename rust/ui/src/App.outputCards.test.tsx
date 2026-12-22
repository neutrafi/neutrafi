import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import App from './App'
import * as api from './lib/api'
import { defaultSettings } from './lib/eq'
import { resetMockBackend, resetOutputsMock } from './lib/mock'
import { copyOutputSound, outputSounds, setOutputTarget } from './lib/soundsApi'

const HDMI = 'HDMI Display Audio'

const chip = () => screen.getByTestId('profile-chip')

describe('the sound of each output on the Outputs page', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock('mac', 'default')
  })

  async function openOutputs() {
    const user = userEvent.setup()
    render(<App />)
    await waitFor(() => expect(chip()).toHaveTextContent('Main Output'))
    await user.click(screen.getByRole('tab', { name: 'Outputs' }))
    await screen.findByLabelText('Sound of Main Output')
    return user
  }

  it('lists correction, target and EQ, and opens EQ on the output to edit', async () => {
    await setOutputTarget('out-hdmi', { preset: 'bassForward' })
    const user = await openOutputs()
    await waitFor(() =>
      expect(screen.getByLabelText('Sound of Main Output')).toHaveTextContent(
        'CorrectionStudio roomTargetFrom the correctionEQFlat',
      ),
    )
    expect(screen.getByLabelText(`Sound of ${HDMI}`)).toHaveTextContent(
      'CorrectionNo correctionTargetBass-forwardEQFlat',
    )
    await user.click(screen.getByRole('button', { name: `Edit the sound of ${HDMI}` }))
    expect(await screen.findByRole('heading', { name: 'EQ' })).toBeInTheDocument()
    expect(screen.getByTestId('viewed-output-notice')).toHaveTextContent(`You are editing ${HDMI}`)
    expect((await outputSounds()).playing).toBe('out-main')
  })

  it('copies the target and EQ of another output and keeps the unsaved EQ it replaces', async () => {
    await api.setSettings({ ...defaultSettings(), preampDb: -6 })
    await copyOutputSound('out-main', 'out-hdmi')
    await api.setSettings({ ...defaultSettings(), preampDb: -3 })
    const user = await openOutputs()

    await user.click(
      screen.getByRole('button', {
        name: `Copy the target and EQ of another output to ${HDMI}`,
      }),
    )
    const menu = screen.getByRole('menu')
    expect(within(menu).queryByText(HDMI)).not.toBeInTheDocument()
    await user.click(within(menu).getByRole('menuitem', { name: 'Main Output' }))

    expect(
      await screen.findByText(/HDMI Display Audio now has the target and EQ of Main Output\./),
    ).toHaveTextContent('Its old EQ is saved as Untitled EQ.')
    const { sounds } = await outputSounds()
    expect(sounds['out-hdmi']).toMatchObject({ correction: null, eq: { preampDb: -3 } })
    expect(
      (await api.eqLibraryList()).find(({ name }) => name === 'Untitled EQ')?.eq,
    ).toMatchObject({ preampDb: -6 })
  })

  it('says which outputs lose their correction before a profile is deleted', async () => {
    const user = await openOutputs()
    await user.click(chip())
    await user.click(await screen.findByRole('menuitem', { name: 'Manage profiles…' }))
    await user.click(await screen.findByRole('button', { name: 'Delete Studio room' }))
    expect(await screen.findByRole('group', { name: 'Confirm delete' })).toHaveTextContent(
      'Main Output will play without a correction.',
    )
    await user.click(screen.getByRole('button', { name: 'Delete profile' }))
    await waitFor(async () =>
      expect((await outputSounds()).sounds['out-main'].correction).toBeNull(),
    )
  })
})
