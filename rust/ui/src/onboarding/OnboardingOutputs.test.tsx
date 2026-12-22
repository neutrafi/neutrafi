import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { resetMockBackend, resetHostMock, resetOutputsMock } from '@/lib/mock'
import { OnboardingHost } from './OnboardingHost'
import { openWizard, resetOnboarding } from './onboardingStore'

const store = vi.hoisted(() => ({ none: false, unnamed: false }))

vi.mock('@/lib/outputsApi', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/outputsApi')>()
  return {
    ...real,
    getOutputsState: async () => {
      const state = await real.getOutputsState()
      if (store.unnamed) for (const device of state.devices) device.transport = 'unknown'
      return store.none ? { ...state, devices: [] } : state
    },
  }
})

describe('onboarding output step', () => {
  beforeEach(() => {
    resetMockBackend()
    resetHostMock()
    resetOnboarding()
    resetOutputsMock()
    store.none = false
    store.unnamed = false
  })

  it('names the connection in words and leaves out one the system does not name', async () => {
    const view = render(<OnboardingHost />)
    openWizard()
    expect(await screen.findByRole('radio', { name: /Main Output/ })).toHaveTextContent(
      'USB · 48.0 kHz',
    )
    view.unmount()

    store.unnamed = true
    render(<OnboardingHost />)
    const row = await screen.findByRole('radio', { name: /Main Output/ })
    expect(row).toHaveTextContent('48.0 kHz')
    expect(row).not.toHaveTextContent(/unknown/i)
    expect(row).not.toHaveTextContent('·')
  })

  it('offers Scan again when no output is connected', async () => {
    const user = userEvent.setup()
    store.none = true
    render(<OnboardingHost />)
    openWizard()
    expect(await screen.findByText(/No connected output found/)).toBeInTheDocument()

    store.none = false
    await user.click(screen.getByRole('button', { name: 'Scan again' }))
    expect(await screen.findByRole('radio', { name: /Main Output/ })).toBeInTheDocument()
  })

  it('moves between outputs with the arrow keys and keeps one Tab stop', async () => {
    const user = userEvent.setup()
    render(<OnboardingHost />)
    openWizard()
    const radios = await screen.findAllByRole('radio')
    expect(radios.length).toBeGreaterThan(1)
    const tabStops = radios.filter((radio) => radio.tabIndex === 0)
    expect(tabStops).toHaveLength(1)

    tabStops[0].focus()
    await user.keyboard('{ArrowDown}')
    await waitFor(() => expect(radios[1]).toHaveFocus())
    await waitFor(() => expect(radios[1]).toHaveAttribute('aria-checked', 'true'))
  })
})
