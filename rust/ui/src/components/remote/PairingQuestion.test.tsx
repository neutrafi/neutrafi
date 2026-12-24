import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import App from '@/App'
import * as api from '@/lib/api'
import { resetMockBackend, simulateRemotePhoneCode } from '@/lib/mock'

/** A phone sends the right code; the main window must ask about it. */
async function phoneSendsCode() {
  act(() => simulateRemotePhoneCode())
  return screen.findByRole('dialog', { name: 'Allow this phone?' })
}

const gone = () =>
  waitFor(() =>
    expect(screen.queryByRole('dialog', { name: 'Allow this phone?' })).not.toBeInTheDocument(),
  )

describe('PairingQuestion', () => {
  beforeEach(async () => {
    resetMockBackend()
    await api.remoteEnable()
  })
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('shows over any page, with the name and the number of the phone', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(await screen.findByRole('tab', { name: 'Check' }))
    const dialog = await phoneSendsCode()
    expect(dialog).toHaveAccessibleDescription(
      'Pixel 8 wants to pair. Allow it only if the phone shows this number. 204 871',
    )
    expect(screen.getByTestId('pairing-question-number')).toHaveTextContent('204 871')
  })

  it('shows over the open pairing sheet, where Escape refuses the phone and keeps the sheet', async () => {
    const user = userEvent.setup()
    const answer = vi.spyOn(api, 'remotePairingAnswer')
    render(<App />)
    await user.click(await screen.findByRole('tab', { name: 'Settings' }))
    await user.click(await screen.findByRole('button', { name: 'Remote devices' }))
    await user.click(await screen.findByRole('button', { name: 'Pair a phone' }))
    const sheet = await screen.findByTestId('phone-handoff-sheet')
    const question = await phoneSendsCode()
    const after = sheet.compareDocumentPosition(question) & Node.DOCUMENT_POSITION_FOLLOWING
    expect(after, 'drawn on top of the sheet').not.toBe(0)
    await user.keyboard('{Escape}')
    await gone()
    expect(answer.mock.calls).toEqual([[expect.any(Number), false]])
    expect(sheet).toBeInTheDocument()
  })

  it.each(["Don't allow", "Close and don't allow"])('%s refuses the phone', async (name) => {
    const user = userEvent.setup()
    const answer = vi.spyOn(api, 'remotePairingAnswer')
    render(<App />)
    const dialog = await phoneSendsCode()
    await user.click(within(dialog).getByRole('button', { name }))
    await gone()
    expect(answer.mock.calls).toEqual([[expect.any(Number), false]])
  })

  it('allows the phone only with a press on Allow, not with a key or click on its way', async () => {
    const user = userEvent.setup()
    const answer = vi.spyOn(api, 'remotePairingAnswer')
    render(<App />)
    const dialog = await phoneSendsCode()
    expect(within(dialog).getByRole('button', { name: "Don't allow" })).toHaveFocus()
    const scrim = dialog.previousElementSibling
    if (!scrim) throw new Error('the dialog has a scrim')
    await user.click(scrim)
    expect(answer).not.toHaveBeenCalled()
    await user.click(within(dialog).getByRole('button', { name: 'Allow' }))
    await gone()
    expect(answer.mock.calls).toEqual([[expect.any(Number), true]])
  })

  it('leaves the pairing sheet with the phone connected after Allow', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(await screen.findByRole('tab', { name: 'Settings' }))
    await user.click(await screen.findByRole('button', { name: 'Remote devices' }))
    await user.click(await screen.findByRole('button', { name: 'Pair a phone' }))
    const question = await phoneSendsCode()
    await user.click(within(question).getByRole('button', { name: 'Allow' }))
    await gone()
    await waitFor(() =>
      expect(screen.getByTestId('phone-handoff-connection')).toHaveTextContent('Phone connected'),
    )
  })

  it('goes away when the status has no question any more', async () => {
    render(<App />)
    await phoneSendsCode()
    await act(() => api.remoteDisable())
    await gone()
  })

  it('shows the name of the phone as text on one line', async () => {
    const phoneName = '<b>Allow</b> '.repeat(5)
    const status = await api.remoteStatus()
    vi.spyOn(api, 'remoteStatus').mockResolvedValue({
      ...status,
      pairingQuestion: { id: 1, phoneName, number: '000463' },
    })
    render(<App />)
    const dialog = await screen.findByRole('dialog', { name: 'Allow this phone?' })
    const name = within(dialog).getByText(phoneName.trim())
    expect(name.tagName).toBe('BDI')
    expect(name).toHaveClass('truncate', 'max-w-full')
    expect(screen.getByTestId('pairing-question-number')).toHaveTextContent('000 463')
  })
})
