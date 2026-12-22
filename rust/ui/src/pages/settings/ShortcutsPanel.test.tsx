import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { getConfig, setConfigSection } from '@/lib/configApi'

import { mockSetShortcutError, resetMockBackend, resetHostMock } from '@/lib/mock'
import { ShortcutsPanel } from './ShortcutsPanel'

describe('ShortcutsPanel', () => {
  beforeEach(async () => {
    resetMockBackend()
    resetHostMock()
  })

  it('names the key of this computer for the tabs', () => {
    const original = navigator.userAgent
    const tabKeys = (agent: string) => {
      Object.defineProperty(navigator, 'userAgent', { value: agent, configurable: true })
      const view = render(<ShortcutsPanel />)
      const row = screen.getByText(/Go to Home, Calibrate/).parentElement
      const text = row?.textContent
      view.unmount()
      return text
    }
    expect(tabKeys('Mozilla/5.0 (Macintosh; Intel Mac OS X 14_2)')).toMatch(/⌘/)
    expect(tabKeys('Mozilla/5.0 (Macintosh; Intel Mac OS X 14_2)')).not.toMatch(/Ctrl/)
    expect(tabKeys('Mozilla/5.0 (X11; Linux x86_64)')).toMatch(/Ctrl/)
    expect(tabKeys('Mozilla/5.0 (X11; Linux x86_64)')).not.toMatch(/⌘/)
    Object.defineProperty(navigator, 'userAgent', { value: original, configurable: true })
  })

  it('adds a shortcut by recording keys and removes it', async () => {
    const user = userEvent.setup()
    render(<ShortcutsPanel />)
    expect(screen.getByTestId('shortcuts-system')).toBeInTheDocument()
    expect(screen.getByText(/System-wide shortcuts work in every app/)).toBeInTheDocument()

    await user.click(screen.getByTestId('shortcut-add'))
    const recorder = screen.getByTestId('shortcut-recorder-add')
    await user.click(recorder)
    expect(recorder).toHaveTextContent('Press keys…')
    fireEvent.keyDown(recorder, { key: 'o', code: 'KeyO', ctrlKey: true, altKey: true })

    const row = await screen.findByTestId('shortcut-row-Ctrl+Alt+O')
    expect(within(row).getByText('Next output')).toBeInTheDocument()
    expect(within(row).getByText('Ctrl')).toBeInTheDocument()
    expect(within(row).getByText('Alt')).toBeInTheDocument()
    expect(within(row).getByText('O')).toBeInTheDocument()
    await waitFor(async () => {
      expect((await getConfig()).config.shortcuts).toEqual({ 'Ctrl+Alt+O': 'output next' })
    })

    await user.click(screen.getByRole('button', { name: 'Remove: Next output' }))
    await waitFor(async () => {
      expect((await getConfig()).config.shortcuts).toEqual({})
    })
    expect(screen.queryByTestId('shortcut-row-Ctrl+Alt+O')).not.toBeInTheDocument()
  })

  it('records again on an existing row', async () => {
    const user = userEvent.setup()
    await setConfigSection('shortcuts', { 'Ctrl+Alt+O': 'output next' })
    render(<ShortcutsPanel />)
    await screen.findByText('Next output')
    await user.click(screen.getByRole('button', { name: 'Record again: Next output' }))
    const recorder = screen.getByTestId('shortcut-recorder-edit')
    fireEvent.keyDown(recorder, { key: 'v', code: 'KeyV', ctrlKey: true, altKey: true })
    await waitFor(async () => {
      expect((await getConfig()).config.shortcuts).toEqual({ 'Ctrl+Alt+V': 'output next' })
    })
    expect(screen.queryByTestId('shortcut-row-Ctrl+Alt+O')).not.toBeInTheDocument()
    expect(await screen.findByTestId('shortcut-row-Ctrl+Alt+V')).toBeInTheDocument()
  })

  it('refuses a combination without a modifier and cancels with Escape', async () => {
    const user = userEvent.setup()
    render(<ShortcutsPanel />)
    await user.click(screen.getByTestId('shortcut-add'))
    const recorder = screen.getByTestId('shortcut-recorder-add')
    await user.click(recorder)
    fireEvent.keyDown(recorder, { key: 'o', code: 'KeyO' })
    expect(await screen.findByText('A shortcut needs Ctrl, Alt or Super.')).toBeInTheDocument()
    expect((await getConfig()).config.shortcuts).toEqual({})

    fireEvent.keyDown(recorder, { key: 'Escape' })
    expect(screen.queryByTestId('shortcut-add-row')).not.toBeInTheDocument()
    expect((await getConfig()).config.shortcuts).toEqual({})
  })

  it('refuses a duplicate and says what uses it', async () => {
    const user = userEvent.setup()
    await setConfigSection('shortcuts', { 'Ctrl+Alt+O': 'output next' })
    render(<ShortcutsPanel />)
    await screen.findByText('Next output')
    await user.click(screen.getByTestId('shortcut-add'))
    const recorder = screen.getByTestId('shortcut-recorder-add')
    await user.click(recorder)
    fireEvent.keyDown(recorder, { key: 'o', code: 'KeyO', ctrlKey: true, altKey: true })
    expect(
      await screen.findByText('Ctrl+Alt+O is already used by Next output.'),
    ).toBeInTheDocument()
    expect((await getConfig()).config.shortcuts).toEqual({ 'Ctrl+Alt+O': 'output next' })
  })

  it('shows the registration error on the shortcut row', async () => {
    await setConfigSection('shortcuts', { 'Ctrl+Alt+O': 'output next' })
    mockSetShortcutError('Ctrl+Alt+O', 'Another app already uses this combination.')
    render(<ShortcutsPanel />)
    expect(
      await screen.findByText('Another app already uses this combination.'),
    ).toBeInTheDocument()
  })
})
