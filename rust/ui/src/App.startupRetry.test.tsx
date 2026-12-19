import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import App from './App'

const store = vi.hoisted(() => ({ failing: true }))

vi.mock('@/lib/api', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...real,
    profileList: async () => {
      if (store.failing) throw new Error('profile store is busy')
      return real.profileList()
    },
  }
})

describe('App startup profile load', () => {
  it('shows the load error with Retry and loads the profile on retry', async () => {
    const user = userEvent.setup()
    render(<App />)

    expect(await screen.findByRole('alert')).toHaveTextContent('profile store is busy')
    store.failing = false
    await user.click(screen.getByRole('button', { name: 'Retry' }))

    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument())
  })
})
