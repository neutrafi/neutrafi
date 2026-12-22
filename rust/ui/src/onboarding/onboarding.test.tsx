import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import * as volumeApi from '@/lib/volumeApi'
import { resetMockBackend, resetHostMock, resetOutputsMock } from '@/lib/mock'

import { HomeSetupChecklist, stepStates } from './HomeSetupChecklist'
import { NAVIGATE_EVENT } from './navigation'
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

  it('counts Next on the output step as choosing the output in use', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    expect(await screen.findByRole('radio', { name: /Main Output/ })).toBeChecked()
    await user.click(screen.getByTestId('wizard-next'))
    await waitFor(() => expect(getOnboarding().outputConfirmed).toBe(true))
  })

  it('walks the steps and then finishes', async () => {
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
    expect(await screen.findByTestId('wizard-step-volume-keys')).toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-volume-later'))
    await user.click(screen.getByRole('radio', { name: /Skip for now/ }))
    await user.click(screen.getByTestId('wizard-next'))
    expect(screen.getByTestId('wizard-step-finish')).toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-finish'))
    expect(screen.queryByTestId('onboarding-wizard')).not.toBeInTheDocument()
    expect(getOnboarding().wizardDone).toBe(true)
  })

  it('reads the microphone access again when the window comes back', async () => {
    const user = userEvent.setup()
    window.history.replaceState({}, '', '/?mockMic=denied')
    render(<OnboardingHost />)
    openWizard()
    await screen.findByRole('radio', { name: /Main Output/ })
    await user.click(screen.getByTestId('wizard-next'))
    const status = await screen.findByTestId('wizard-mic-status')
    await waitFor(() => expect(status).toHaveTextContent('Blocked'))
    // Allowed in System Settings meanwhile.
    window.history.replaceState({}, '', '/?mockMic=authorized')
    window.dispatchEvent(new Event('focus'))
    await waitFor(() => expect(status).toHaveTextContent('Allowed'))
    window.history.replaceState({}, '', '/')
  })

  it('on macOS the volume-keys step explains the way first and stays open after Allow', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    await user.click(await screen.findByRole('radio', { name: /Main Output/ }))
    await user.click(screen.getByTestId('wizard-next'))
    await user.click(await screen.findByTestId('wizard-next'))
    expect(await screen.findByTestId('wizard-step-volume-keys')).toHaveTextContent(
      /only with Input Monitoring/,
    )
    expect(screen.queryByTestId('wizard-next')).not.toBeInTheDocument()
    const ask = vi.spyOn(volumeApi, 'requestVolumeKeys')
    await user.click(screen.getByTestId('wizard-volume-allow'))
    expect(ask).toHaveBeenCalledOnce()
    ask.mockRestore()
    expect(getOnboarding().volumeKeysAsked).toBe(true)
    // The steps to follow in System Settings stay readable.
    await user.click(await screen.findByRole('button', { name: 'Next' }))
    expect(await screen.findByTestId('wizard-step-correction')).toBeInTheDocument()
  })

  it('goes on at the volume keys after macOS restarted the app for them', async () => {
    const user = userEvent.setup()
    resetOnboarding({ permissionsSeen: true, volumeKeysAsked: true })
    render(<OnboardingHost />)
    openWizard()
    expect(await screen.findByTestId('wizard-step-volume-keys')).toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-skip'))
    // Running setup again starts at the first step.
    openWizard()
    expect(await screen.findByRole('radio', { name: /Main Output/ })).toBeInTheDocument()
  })

  it('on macOS says the volume keys are allowed instead of asking again', async () => {
    const user = userEvent.setup()
    const status = vi.spyOn(volumeApi, 'getMediaKeysStatus').mockResolvedValue({
      enabled: true,
      takeOver: false,
      trusted: true,
      permission: 'inputMonitoring',
      active: true,
      platform: 'macos',
    })
    render(<OnboardingHost />)
    openWizard()
    await user.click(await screen.findByRole('radio', { name: /Main Output/ }))
    await user.click(screen.getByTestId('wizard-next'))
    await user.click(await screen.findByTestId('wizard-next'))
    expect(await screen.findByText(/macOS allows it/)).toBeInTheDocument()
    expect(screen.queryByTestId('wizard-volume-allow')).not.toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-volume-next'))
    expect(await screen.findByTestId('wizard-step-correction')).toBeInTheDocument()
    status.mockRestore()
  })

  it('on Linux the wizard offers room measurement and says there is no microphone prompt', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    await user.click(await screen.findByRole('radio', { name: /Main Output/ }))
    await user.click(screen.getByTestId('wizard-next'))
    expect(await screen.findByTestId('wizard-step-permissions')).toBeInTheDocument()
    expect(screen.getByTestId('wizard-step-permissions')).toHaveTextContent(
      'Linux does not ask for microphone access.',
    )
    expect(screen.queryByRole('button', { name: 'Allow microphone' })).not.toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-next'))
    await screen.findByTestId('wizard-step-correction')
    const choices = screen.getAllByRole('radio')
    expect(choices.map((radio) => radio.tabIndex)).toEqual([0, -1, -1])
    choices[0].focus()
    await user.keyboard('{ArrowUp}')
    expect(choices[2]).toHaveFocus()
    expect(choices[2]).toBeChecked()
    await user.keyboard('{ArrowDown}')
    expect(screen.getByRole('radio', { name: /Measure my room/ })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: /Import a headphone profile/ })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: /Measure my room/ })).toHaveAttribute(
      'aria-checked',
      'true',
    )
    await user.click(screen.getByTestId('wizard-next'))
    expect(screen.getByTestId('wizard-finish')).toHaveTextContent(/^Done/)
    window.history.replaceState({}, '', '/')
  })

  it('skipping counts as seen', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    await user.click(await screen.findByTestId('wizard-skip'))
    expect(getOnboarding().wizardDone).toBe(true)
  })

  it('stays open after a click beside it, and Escape still ends it', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    const beside = (await screen.findByTestId('onboarding-wizard')).firstElementChild!
    await user.click(beside)
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(getOnboarding().wizardDone).toBe(false)
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(getOnboarding().wizardDone).toBe(true)
  })

  it('checklist stays hidden until the wizard was seen, shows every step, can be dismissed', async () => {
    const user = userEvent.setup()
    render(<HomeSetupChecklist />)
    expect(screen.queryByTestId('setup-checklist')).not.toBeInTheDocument()

    resetOnboarding({ wizardDone: true })
    expect(await screen.findByTestId('setup-checklist')).toBeInTheDocument()
    expect(screen.getByTestId('checklist-output')).toHaveAttribute('data-state', 'current')
    expect(screen.getByTestId('checklist-correction')).toHaveAttribute('data-state', 'todo')
    expect(screen.getByTestId('checklist-plugin')).toHaveAttribute('data-state', 'todo')
    await user.click(screen.getByRole('button', { name: 'Not now: Set up the plugin' }))
    await waitFor(() =>
      expect(screen.getByTestId('checklist-plugin')).toHaveAttribute('data-state', 'done'),
    )
    expect(
      screen.queryByRole('button', { name: 'Not now: Set up the plugin' }),
    ).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByTestId('setup-checklist')).not.toBeInTheDocument()
  })

  it('each step tile runs its action', async () => {
    resetOnboarding({ wizardDone: true, outputConfirmed: true })
    const user = userEvent.setup()
    const seen: unknown[] = []
    const onNavigate = (event: Event) => seen.push((event as CustomEvent).detail)
    window.addEventListener(NAVIGATE_EVENT, onNavigate)
    render(<HomeSetupChecklist />)
    await user.click(await screen.findByRole('button', { name: /^Correct your sound/ }))
    await user.click(screen.getByRole('button', { name: /^Pair a phone/ }))
    window.removeEventListener(NAVIGATE_EVENT, onNavigate)
    expect(seen).toEqual([{ tab: 'calibrate' }, { tab: 'settings', section: 'remote' }])
  })

  it('marks done steps and still hides the card when every task is done', async () => {
    resetOnboarding({
      wizardDone: true,
      outputConfirmed: true,
      pluginSkipped: true,
      phoneSkipped: true,
    })
    render(<HomeSetupChecklist />)
    // Microphone and correction remain.
    expect(await screen.findByTestId('checklist-permissions')).toHaveAttribute(
      'data-state',
      'current',
    )
    expect(screen.getByTestId('checklist-output')).toHaveAttribute('data-state', 'done')
    expect(screen.getByTestId('checklist-correction')).toHaveAttribute('data-state', 'todo')
    expect(screen.getByRole('progressbar', { name: 'Setup progress' })).toHaveAttribute(
      'aria-valuenow',
      '3',
    )
  })

  it('stepStates: done stays done, the first open step is next, the rest are open', () => {
    expect(stepStates([{ done: true }, { done: false }, { done: true }, { done: false }])).toEqual([
      'done',
      'current',
      'done',
      'todo',
    ])
    expect(stepStates([{ done: true }, { done: true }])).toEqual(['done', 'done'])
  })
})
