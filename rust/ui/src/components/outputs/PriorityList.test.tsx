import { resetOutputsMock } from '@/lib/mock'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { OutputsPage } from '@/pages/outputs/OutputsPage'
import { setFallback, setPriority } from '@/lib/outputsApi'

describe('Priority list', () => {
  beforeEach(() => {
    resetOutputsMock('mac', 'default')
  })

  it('shows the list only for Priority list, adds, reorders with focus and a live region, and removes', async () => {
    const user = userEvent.setup()
    render(<OutputsPage />)
    const fallback = await screen.findByRole('combobox', { name: 'When an output disconnects' })
    expect(screen.queryByTestId('priority-list')).not.toBeInTheDocument()

    await user.selectOptions(fallback, 'priority')
    expect(await screen.findByTestId('priority-list')).toBeInTheDocument()

    await user.selectOptions(screen.getByRole('combobox', { name: 'Add an output' }), 'out-main')
    await waitFor(() =>
      expect(
        within(screen.getByRole('list', { name: 'Priority outputs' })).getAllByRole('listitem'),
      ).toHaveLength(1),
    )
    await user.selectOptions(screen.getByRole('combobox', { name: 'Add an output' }), 'out-builtin')
    await waitFor(() =>
      expect(
        within(screen.getByRole('list', { name: 'Priority outputs' })).getAllByRole('listitem'),
      ).toHaveLength(2),
    )
    const list = screen.getByRole('list', { name: 'Priority outputs' })
    expect(
      within(list)
        .getAllByRole('listitem')
        .map((row) => row.textContent),
    ).toEqual([
      expect.stringContaining('Main Output'),
      expect.stringContaining('MacBook Pro Speakers'),
    ])

    await user.click(screen.getByRole('button', { name: 'Move MacBook Pro Speakers up' }))
    await waitFor(() =>
      expect(
        within(screen.getByRole('list', { name: 'Priority outputs' }))
          .getAllByRole('listitem')
          .map((row) => row.textContent),
      ).toEqual([
        expect.stringContaining('MacBook Pro Speakers'),
        expect.stringContaining('Main Output'),
      ]),
    )
    expect(screen.getByTestId('priority-announcement')).toHaveTextContent(
      'MacBook Pro Speakers moved to position 1 of 2.',
    )
    expect(document.activeElement).toHaveRole('button')
    expect(document.activeElement).toHaveAttribute('aria-label', 'Move MacBook Pro Speakers down')

    await user.click(screen.getByRole('button', { name: 'Remove MacBook Pro Speakers' }))
    await waitFor(() =>
      expect(
        within(screen.getByRole('list', { name: 'Priority outputs' })).getAllByRole('listitem'),
      ).toHaveLength(1),
    )
  })

  it('marks entries that are not connected and offers only unlisted outputs', async () => {
    resetOutputsMock('mac', 'missing')
    await setFallback('priority')
    await setPriority([
      { name: 'Main Output', id: 'out-main' },
      { name: 'Ghost', id: 'gone' },
      { name: 'MacBook Pro Speakers' },
    ])
    render(<OutputsPage />)
    const list = await screen.findByRole('list', { name: 'Priority outputs' })
    const rows = within(list).getAllByRole('listitem')
    expect(rows[0]).toHaveTextContent('Main Output')
    expect(rows[0]).toHaveTextContent('Not connected')
    expect(rows[1]).toHaveTextContent('Ghost')
    expect(rows[1]).toHaveTextContent('Not connected')
    expect(rows[2]).toHaveTextContent('MacBook Pro Speakers')
    expect(rows[2]).not.toHaveTextContent('Not connected')

    const add = screen.getByRole('combobox', { name: 'Add an output' })
    const options = within(add)
      .getAllByRole('option')
      .map((option) => option.textContent)
    expect(options).toContain('HDMI Display Audio')
    expect(options).not.toContain('Main Output')
    expect(options).not.toContain('MacBook Pro Speakers')
  })
})
