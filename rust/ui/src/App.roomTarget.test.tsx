import { fireEvent, render, screen, waitFor } from '@testing-library/react'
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
    const getCorrection = vi.spyOn(api, 'getCorrection').mockImplementation(async (output) => {
      const snapshot = await realGet(output)
      return room.applied ? { ...snapshot, headroomDb: -9 } : snapshot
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

  it('lists the targets in the EQ library only where they are heard', async () => {
    const user = userEvent.setup()
    render(<App />)
    const chip = screen.getByTestId('profile-chip')
    await waitFor(() => expect(chip).toHaveTextContent('Studio room'))
    await user.click(screen.getByRole('tab', { name: 'EQ' }))
    expect(await screen.findByRole('region', { name: 'My EQ' })).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: 'Targets' })).not.toBeInTheDocument(),
    )

    await user.click(chip)
    await user.click(await screen.findByRole('menuitemradio', { name: /^Flat/ }))
    expect(await screen.findByRole('region', { name: 'Targets' })).toBeInTheDocument()
  })

  it('keeps an unsaved custom target while another tab is open', async () => {
    const user = userEvent.setup()
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room'))
    const openEditor = async () => {
      await user.click(screen.getByRole('tab', { name: 'EQ' }))
      await user.click(await screen.findByRole('button', { name: 'Target' }))
      return screen.findByTestId('room-target-section')
    }
    await openEditor()
    await user.click(await screen.findByRole('button', { name: 'Custom target' }))
    const points = await screen.findAllByTestId('custom-target-point')
    fireEvent.keyDown(points[2], { key: 'ArrowUp' })
    const drawn = screen.getAllByTestId('custom-target-point')[2].getAttribute('aria-label')
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'Mine')

    await user.click(screen.getByRole('tab', { name: 'Home' }))
    await openEditor()
    expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue('Mine')
    expect(screen.getAllByTestId('custom-target-point')[2]).toHaveAttribute('aria-label', drawn)

    // Cancel is the way to drop it.
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await user.click(screen.getByRole('tab', { name: 'Home' }))
    await openEditor()
    expect(screen.queryByTestId('custom-target-editor')).not.toBeInTheDocument()
  })
})
