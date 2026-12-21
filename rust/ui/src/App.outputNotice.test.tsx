import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import { resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import * as outputsApi from '@/lib/outputsApi'

const captured = vi.hoisted(() => ({
  handler: null as ((message: string) => void) | null,
}))

vi.mock('@/lib/outputsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/outputsApi')>()
  return {
    ...actual,
    subscribeOutputNotices: vi.fn(async (onNotice: (message: string) => void) => {
      captured.handler = onNotice
      return () => {}
    }),
  }
})

describe('output notices', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
    captured.handler = null
    vi.clearAllMocks()
  })

  it('shows an output notice once on every page through the shell notice', async () => {
    render(<App />)
    await screen.findByRole('heading', { name: 'Home' })
    await waitFor(() => expect(captured.handler).not.toBeNull())
    await waitFor(() => expect(screen.getByTestId('toast')).toHaveTextContent('Preview mode'))
    act(() => captured.handler?.('Desk Speakers disconnected. Playing through Built-in Speakers.'))
    expect(screen.getByTestId('toast')).toHaveTextContent('Desk Speakers disconnected.')

    fireEvent.click(screen.getByRole('tab', { name: 'Outputs' }))
    await screen.findByRole('heading', { name: 'Outputs' })
    act(() => captured.handler?.('Desk Speakers is back. Now playing through Desk Speakers.'))
    expect(
      screen.getAllByText('Desk Speakers is back. Now playing through Desk Speakers.'),
    ).toHaveLength(1)
    expect(outputsApi.subscribeOutputNotices).toHaveBeenCalledTimes(1)
  })
})
