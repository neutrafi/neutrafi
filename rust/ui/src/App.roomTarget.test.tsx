import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import * as api from './lib/api'
import { resetMockBackend } from './lib/mock'

const room = vi.hoisted(() => ({ applied: false }))

vi.mock('@/lib/roomApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/roomApi')>()
  return {
    ...actual,
    roomApplyTarget: vi.fn(async (profileId: string, roomTarget: unknown) => {
      room.applied = true
      return actual.roomApplyTarget(profileId, roomTarget as never)
    }),
  }
})

describe('App room target apply', () => {
  beforeEach(() => {
    resetMockBackend()
    room.applied = false
  })

  it('refreshes the Correction snapshot after a room target is applied', async () => {
    const user = userEvent.setup()
    const realGet = api.getCorrection
    const getCorrection = vi.spyOn(api, 'getCorrection').mockImplementation(async () => {
      const snapshot = await realGet()
      return room.applied ? { ...snapshot, headroomDb: -9, activeHeadroomDb: -9 } : snapshot
    })
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room'))
    expect(screen.getByTestId('headroom-value')).toHaveTextContent('−4.0 dB')

    await user.click(screen.getByRole('tab', { name: 'EQ' }))
    await user.click(await screen.findByRole('button', { name: 'Target' }))
    await screen.findByTestId('room-target-section')
    await user.click(await screen.findByRole('button', { name: /Studio flat/ }))
    await user.click(await screen.findByRole('button', { name: 'Apply' }))
    await waitFor(() => expect(room.applied).toBe(true))
    await screen.findByText(/Applied to Studio room\./)

    await user.click(screen.getByRole('tab', { name: 'Home' }))
    await screen.findByRole('heading', { name: 'Home' })
    expect(getCorrection).toHaveBeenCalled()
    expect(screen.getByTestId('headroom-value')).toHaveTextContent('−9.0 dB')
  })
})
