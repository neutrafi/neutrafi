import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { resetHostMock } from '@/lib/hostApi'
import { resetMockBackend } from '@/lib/mock'
import { ShortcutsPanel } from './ShortcutsPanel'

const store = vi.hoisted(() => ({ stateFails: false, pauseFails: false }))

vi.mock('@/lib/shortcutsApi', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/shortcutsApi')>()
  return {
    ...real,
    getShortcutsState: async () => {
      if (store.stateFails) throw new Error('shortcut service unavailable')
      return real.getShortcutsState()
    },
    setShortcutsPaused: async (paused: boolean) => {
      if (paused && store.pauseFails) throw new Error('could not pause shortcuts')
      return real.setShortcutsPaused(paused)
    },
  }
})

describe('ShortcutsPanel errors', () => {
  beforeEach(() => {
    resetMockBackend()
    resetHostMock()
    store.stateFails = false
    store.pauseFails = false
  })

  it('shows a failed shortcut list with Retry and loads it on retry', async () => {
    const user = userEvent.setup()
    store.stateFails = true
    render(<ShortcutsPanel />)

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not read your shortcuts: shortcut service unavailable',
    )
    store.stateFails = false
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() =>
      expect(screen.queryByTestId('shortcuts-load-error')).not.toBeInTheDocument(),
    )
  })

  it('cancels recording and shows the error when shortcuts cannot pause', async () => {
    const user = userEvent.setup()
    store.pauseFails = true
    render(<ShortcutsPanel />)

    await user.click(await screen.findByTestId('shortcut-add'))
    await user.click(screen.getByTestId('shortcut-recorder-add'))

    expect(await screen.findByRole('alert')).toHaveTextContent('could not pause shortcuts')
    expect(screen.getByTestId('shortcut-recorder-add')).toHaveTextContent('Record shortcut')
  })
})
