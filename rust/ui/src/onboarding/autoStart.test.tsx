import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { resetHostMock, resetMockBackend, resetOutputsMock } from '@/lib/mock'
import { OnboardingHost } from './OnboardingHost'
import { openWizard, resetOnboarding } from './onboardingStore'

describe('audio starts by itself only after setup explained it', () => {
  let explained: ReturnType<typeof vi.spyOn>

  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
    resetHostMock()
    resetOnboarding()
    explained = vi.spyOn(api, 'audioExplained').mockResolvedValue()
  })

  afterEach(() => {
    vi.restoreAllMocks()
    window.history.replaceState({}, '', '/')
  })

  const toPermissions = async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    await screen.findByRole('radio', { name: /Main Output/ })
    await user.click(screen.getByTestId('wizard-next'))
    await screen.findByTestId('wizard-step-permissions')
    return user
  }

  it('on macOS waits for the Permissions step and the end of setup', async () => {
    const user = await toPermissions()
    await user.click(screen.getByTestId('wizard-next'))
    await screen.findByTestId('wizard-step-volume-keys')
    expect(explained).not.toHaveBeenCalled()
    await user.click(screen.getByTestId('wizard-skip'))
    await waitFor(() => expect(explained).toHaveBeenCalledTimes(1))
  })

  it('on macOS a setup skipped before the Permissions step leaves the start to the user', async () => {
    const user = await toPermissions()
    await user.click(screen.getByTestId('wizard-skip'))
    await waitFor(() => expect(screen.queryByTestId('onboarding-wizard')).not.toBeInTheDocument())
    expect(explained).not.toHaveBeenCalled()
  })

  it('on Linux, which asks nothing, audio may start once setup is over', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    const user = await toPermissions()
    expect(explained).not.toHaveBeenCalled()
    await user.click(screen.getByTestId('wizard-skip'))
    await waitFor(() => expect(explained).toHaveBeenCalledTimes(1))
  })
})
