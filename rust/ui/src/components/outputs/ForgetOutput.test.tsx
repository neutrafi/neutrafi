import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { OutputViewProvider, useOutputViewState } from '@/hooks/useOutputView'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import { resetOutputsMock } from '@/lib/mock/outputsState'
import { soundOf } from '@/lib/mock/sounds'
import { newSound } from '@/lib/outputView'
import { ForgetOutput } from './ForgetOutput'

const quiet = { ...defaultSettings(), preampDb: -6 }
const onNotice = vi.fn()

/** Every output of the app, as the Outputs page has them. */
function Outputs() {
  const view = useOutputViewState()
  return (
    <OutputViewProvider value={view}>
      <p>Shown: {view.shown?.id}</p>
      <ul>
        {view.outputs.map((output) => (
          <li key={output.id} aria-label={output.id}>
            <button type="button" onClick={() => view.view(output.id)}>
              Edit
            </button>
            <ForgetOutput output={output} entries={[]} onNotice={onNotice} />
          </li>
        ))}
      </ul>
    </OutputViewProvider>
  )
}

const row = (id: string) => within(screen.getByRole('listitem', { name: id }))
const forgetButton = (id: string) => row(id).queryByRole('button', { name: /^Forget this output/ })

describe('Forget this output', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock('mac', 'default')
    onNotice.mockReset()
    mockState.otherSounds['old-dac'] = { ...newSound(), name: 'Old DAC', eq: quiet }
  })

  it('asks before it forgets an output that is not connected, and then follows the sound', async () => {
    const user = userEvent.setup()
    render(<Outputs />)
    await screen.findByRole('listitem', { name: 'old-dac' })
    await user.click(row('old-dac').getByRole('button', { name: 'Edit' }))
    expect(screen.getByText('Shown: old-dac')).toBeInTheDocument()

    await user.click(forgetButton('old-dac')!)
    let dialog = within(screen.getByRole('dialog', { name: 'Forget Old DAC?' }))
    expect(dialog.getByText(/plays like a new output/)).toBeInTheDocument()
    expect(dialog.getByText(/not saved in your library/)).toBeInTheDocument()
    expect(dialog.queryByText(/It plays now/)).not.toBeInTheDocument()
    await user.click(dialog.getByRole('button', { name: 'Cancel' }))
    expect(soundOf('old-dac').eq).toEqual(quiet)

    await user.click(forgetButton('old-dac')!)
    dialog = within(screen.getByRole('dialog'))
    await user.click(dialog.getByRole('button', { name: 'Forget this output' }))
    await waitFor(() =>
      expect(screen.queryByRole('listitem', { name: 'old-dac' })).not.toBeInTheDocument(),
    )
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByText('Shown: out-main')).toBeInTheDocument()
    expect(mockState.otherSounds).not.toHaveProperty('old-dac')
    expect(onNotice).toHaveBeenCalledWith(expect.stringContaining('Old DAC is forgotten'))
  })

  it('says that the output that plays changes at once', async () => {
    const user = userEvent.setup()
    mockState.settings = quiet
    render(<Outputs />)
    await screen.findByRole('listitem', { name: 'out-main' })
    await user.click(forgetButton('out-main')!)
    const dialog = within(screen.getByRole('dialog'))
    expect(dialog.getByText(/you hear the change at once/)).toBeInTheDocument()
    await user.click(dialog.getByRole('button', { name: 'Forget this output' }))
    // Still connected, so it stays; there is nothing left to forget.
    await waitFor(() => expect(forgetButton('out-main')).not.toBeInTheDocument())
    expect(row('out-main')).toBeDefined()
    expect(mockState.settings).toEqual(defaultSettings())
  })

  it('has no button for an output with nothing set', async () => {
    render(<Outputs />)
    await screen.findByRole('listitem', { name: 'out-builtin' })
    expect(forgetButton('out-builtin')).not.toBeInTheDocument()
  })

  it('says why it could not forget', async () => {
    const user = userEvent.setup()
    const soundsApi = await import('@/lib/soundsApi')
    vi.spyOn(soundsApi, 'forgetOutputSound').mockRejectedValueOnce(new Error('disk full'))
    render(<Outputs />)
    await screen.findByRole('listitem', { name: 'old-dac' })
    await user.click(forgetButton('old-dac')!)
    await user.click(
      within(screen.getByRole('dialog')).getByRole('button', { name: 'Forget this output' }),
    )
    await waitFor(() =>
      expect(onNotice).toHaveBeenCalledWith('Could not forget Old DAC: disk full'),
    )
    expect(row('old-dac')).toBeDefined()
  })
})
