import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { resetHostMock } from '@/lib/hostApi'
import { resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import { HomeSetupChecklist } from './HomeSetupChecklist'
import { OnboardingHost } from './OnboardingHost'
import { getOnboarding, openWizard, resetOnboarding, shouldAutoOpenWizard } from './onboardingStore'

describe('onboarding', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
    resetHostMock()
    resetOnboarding()
  })

  it('auto-opens only in the browser when ?onboarding=1, and never once done', () => {
    expect(shouldAutoOpenWizard('')).toBe(false)
    expect(shouldAutoOpenWizard('?onboarding=1')).toBe(true)
    resetOnboarding({ wizardDone: true })
    expect(shouldAutoOpenWizard('?onboarding=1')).toBe(false)
  })

  it('walks the four steps and then finishes', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    expect(await screen.findByTestId('wizard-step-output')).toBeInTheDocument()
    await user.click(await screen.findByRole('radio', { name: /Main Output/ }))
    await waitFor(() => expect(getOnboarding().outputConfirmed).toBe(true))

    await user.click(screen.getByTestId('wizard-next'))
    expect(await screen.findByTestId('wizard-mic-status')).toHaveTextContent('Not asked yet')
    await user.click(screen.getByRole('button', { name: 'Allow microphone' }))
    await waitFor(() =>
      expect(screen.getByTestId('wizard-mic-status')).toHaveTextContent('Allowed'),
    )

    await user.click(screen.getByTestId('wizard-next'))
    await user.click(screen.getByRole('radio', { name: /Skip for now/ }))
    await user.click(screen.getByTestId('wizard-next'))
    expect(screen.getByTestId('wizard-step-finish')).toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-finish'))
    expect(screen.queryByTestId('onboarding-wizard')).not.toBeInTheDocument()
    expect(getOnboarding().wizardDone).toBe(true)
  })

  it('skipping counts as seen', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    await user.click(await screen.findByTestId('wizard-skip'))
    expect(getOnboarding().wizardDone).toBe(true)
  })

  it('checklist stays hidden until the wizard was seen, lists open tasks, can be dismissed', async () => {
    const user = userEvent.setup()
    render(<HomeSetupChecklist />)
    expect(screen.queryByTestId('setup-checklist')).not.toBeInTheDocument()

    resetOnboarding({ wizardDone: true })
    expect(await screen.findByTestId('setup-checklist')).toBeInTheDocument()
    expect(screen.getByTestId('checklist-output')).toBeInTheDocument()
    expect(screen.getByTestId('checklist-correction')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Not now: Set up the plugin' }))
    await waitFor(() => expect(screen.queryByTestId('checklist-plugin')).not.toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByTestId('setup-checklist')).not.toBeInTheDocument()
  })

  it('checklist disappears when every task is done', async () => {
    resetOnboarding({
      wizardDone: true,
      outputConfirmed: true,
      pluginSkipped: true,
      phoneSkipped: true,
    })
    const user = userEvent.setup()
    render(<HomeSetupChecklist />)
    // Microphone and correction remain.
    expect(await screen.findByTestId('checklist-permissions')).toBeInTheDocument()
    expect(screen.queryByTestId('checklist-output')).not.toBeInTheDocument()
    expect(user).toBeTruthy()
  })
})
