import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { hostPermissions } from '@/lib/hostApi'
import { resetMockBackend, resetHostMock } from '@/lib/mock'
import * as volumeApi from '@/lib/volumeApi'
import { PermissionsPanel } from './PermissionsPanel'

vi.mock('@/lib/hostApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/hostApi')>()
  return { ...actual, hostPermissions: vi.fn(actual.hostPermissions) }
})

describe('PermissionsPanel', () => {
  beforeEach(() => {
    resetMockBackend()
    resetHostMock()
  })
  afterEach(() => {
    window.history.replaceState({}, '', '/')
  })

  it('shows Unknown and Retry when the read fails, then recovers on Retry', async () => {
    const user = userEvent.setup()
    vi.mocked(hostPermissions).mockRejectedValueOnce(new Error('portal down'))
    render(<PermissionsPanel />)
    expect(await screen.findByRole('alert')).toHaveTextContent('portal down')
    expect(screen.getByTestId('permission-microphone')).toHaveTextContent('Unknown')
    expect(screen.getByTestId('permission-system-audio')).toHaveTextContent('Unknown')
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() =>
      expect(screen.getByTestId('permission-microphone')).toHaveTextContent('Not asked yet'),
    )
    expect(screen.queryByRole('button', { name: 'Retry' })).not.toBeInTheDocument()
  })

  it('on Windows offers no System Settings button for the unused microphone or system audio', async () => {
    window.history.replaceState({}, '', '/?platform=win')
    render(<PermissionsPanel />)
    expect(await screen.findByTestId('permission-system-audio')).toHaveTextContent(
      'Not applicable on this system',
    )
    expect(screen.queryByRole('button', { name: 'Open System Settings' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('permission-volume-keys')).not.toBeInTheDocument()
  })

  it('on macOS explains the volume keys permission by its name and asks on Allow', async () => {
    const user = userEvent.setup()
    window.history.replaceState({}, '', '/?platform=mac')
    const ask = vi.spyOn(volumeApi, 'requestVolumeKeys')
    render(<PermissionsPanel />)
    await waitFor(() =>
      expect(screen.getByTestId('permission-volume-keys')).toHaveTextContent('Not allowed'),
    )
    expect(screen.getByText('System & App Protection Override')).toBeInTheDocument()
    expect(screen.getAllByRole('listitem')).toHaveLength(4)
    await user.click(screen.getByTestId('permission-volume-keys-allow'))
    expect(ask).toHaveBeenCalledOnce()
    ask.mockRestore()
  })
})
