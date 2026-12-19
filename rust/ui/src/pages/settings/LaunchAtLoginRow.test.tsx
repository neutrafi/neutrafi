import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { getConfig } from '@/lib/configApi'
import { resetHostMock } from '@/lib/hostApi'
import { mockSetLaunchAtLoginError, resetMockBackend } from '@/lib/mock'
import { LaunchAtLoginRow } from './LaunchAtLoginRow'

describe('LaunchAtLoginRow', () => {
  beforeEach(() => {
    resetMockBackend()
    resetHostMock()
  })

  it('on macOS says the Background item notice may appear and where to manage it', async () => {
    render(<LaunchAtLoginRow />)
    expect(await screen.findByText(/System Settings › General › Login Items/)).toHaveTextContent(
      'Background item added',
    )
  })

  it('on Windows does not mention macOS Login Items', async () => {
    window.history.replaceState({}, '', '/?platform=win')
    render(<LaunchAtLoginRow />)
    expect(screen.getByText('Starts hidden in the tray.')).toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Open at login' })).toBeEnabled())
    expect(screen.queryByText(/Login Items/)).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('switches the login item on, keeps the file value and shows errors beside it', async () => {
    const user = userEvent.setup()
    render(<LaunchAtLoginRow />)
    const toggle = screen.getByRole('switch', { name: 'Open at login' })
    expect(screen.getByText('Starts hidden in the tray.')).toBeInTheDocument()
    await waitFor(() => expect(toggle).toBeEnabled())
    expect(toggle).not.toBeChecked()

    await user.click(toggle)
    await waitFor(() => expect(toggle).toBeChecked())
    expect((await getConfig()).config.general.launch_at_login).toBe(true)

    mockSetLaunchAtLoginError('Could not update Open at login: denied')
    await user.click(toggle)
    expect(await screen.findByTestId('launch-at-login-error')).toHaveTextContent(
      'Could not update Open at login: denied',
    )
    expect(toggle).not.toBeChecked()
    expect((await getConfig()).config.general.launch_at_login).toBe(false)
  })
})
