import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import * as hostApi from '@/lib/hostApi'
import { EffectSetupNotice } from './EffectSetupNotice'

const audio = {
  running: false,
  sampleRate: 0,
  bufferFrames: 0,
  message: 'Correction is not set up on Speakers.',
  effectState: 'not_set_up',
  setupOutputId: '{0.0.0.00000000}.{aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa}',
  setupOutputName: 'Speakers',
}

vi.mock('@/hooks/useSystemAudio', () => ({
  useSystemAudio: () => ({
    audio,
    busy: false,
    error: null,
    start: vi.fn(),
    stop: vi.fn(),
    restart: vi.fn(),
  }),
}))

describe('EffectSetupNotice', () => {
  beforeEach(() => {
    vi.restoreAllMocks()
  })

  it('says correction is not set up with one Set up button and explains first', async () => {
    render(<EffectSetupNotice />)
    expect(screen.getByText('Correction is not set up on Speakers.')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Set up' }))
    const dialog = await screen.findByTestId('effect-setup-dialog')
    expect(dialog).toHaveTextContent('Windows will ask for an administrator')
    expect(dialog).toHaveTextContent('Sound stops for a moment')
    fireEvent.click(screen.getByTestId('effect-setup-cancel'))
    expect(screen.queryByTestId('effect-setup-dialog')).not.toBeInTheDocument()
  })

  it('calls effect_setup for the output and shows success', async () => {
    const setup = vi.spyOn(api, 'effectSetup').mockResolvedValue(undefined)
    render(<EffectSetupNotice />)
    fireEvent.click(screen.getByRole('button', { name: 'Set up' }))
    fireEvent.click(await screen.findByTestId('effect-setup-confirm'))
    expect(await screen.findByText('Correction is set up on Speakers.')).toBeInTheDocument()
    expect(setup).toHaveBeenCalledWith(audio.setupOutputId)
    expect(screen.queryByTestId('effect-setup-notice')).not.toBeInTheDocument()
  })

  it('offers the setup again when the effect is removed later', async () => {
    vi.spyOn(api, 'effectSetup').mockResolvedValue(undefined)
    const { rerender } = render(<EffectSetupNotice />)
    fireEvent.click(screen.getByRole('button', { name: 'Set up' }))
    fireEvent.click(await screen.findByTestId('effect-setup-confirm'))
    expect(await screen.findByText('Correction is set up on Speakers.')).toBeInTheDocument()
    audio.effectState = 'ready'
    rerender(<EffectSetupNotice />)
    expect(screen.getByText('Correction is set up on Speakers.')).toBeInTheDocument()
    audio.effectState = 'not_set_up'
    rerender(<EffectSetupNotice />)
    expect(screen.getByRole('button', { name: 'Set up' })).toBeInTheDocument()
    expect(screen.queryByText('Correction is set up on Speakers.')).not.toBeInTheDocument()
  })

  it('says after a setup that audio enhancements are off, and opens the Sound settings', async () => {
    vi.spyOn(api, 'effectSetup').mockResolvedValue(undefined)
    const open = vi.spyOn(hostApi, 'hostOpenSystemSettings').mockResolvedValue(undefined)
    const { rerender } = render(<EffectSetupNotice />)
    fireEvent.click(screen.getByRole('button', { name: 'Set up' }))
    fireEvent.click(await screen.findByTestId('effect-setup-confirm'))
    expect(await screen.findByText('Correction is set up on Speakers.')).toBeInTheDocument()

    const before = { ...audio }
    Object.assign(audio, {
      effectState: 'enhancements_off',
      message: 'Audio enhancements are off for Speakers.',
    })
    rerender(<EffectSetupNotice />)
    expect(screen.getByText('Correction is set up on Speakers.')).toBeInTheDocument()
    expect(screen.getByText('Audio enhancements are off for Speakers.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Set up' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Open Sound settings' }))
    expect(open).toHaveBeenCalledWith('sound')
    Object.assign(audio, before)
  })

  it('reports a cancelled administrator prompt and a failure', async () => {
    const setup = vi.spyOn(api, 'effectSetup')
    setup.mockRejectedValueOnce({ code: 'effect.setup_cancelled', message: 'Setup was cancelled.' })
    render(<EffectSetupNotice />)
    fireEvent.click(screen.getByRole('button', { name: 'Set up' }))
    fireEvent.click(await screen.findByTestId('effect-setup-confirm'))
    expect(await screen.findByText('Setup was cancelled. Nothing changed.')).toBeInTheDocument()

    setup.mockRejectedValueOnce(new Error('Setup failed (exit code 1).'))
    fireEvent.click(screen.getByRole('button', { name: 'Set up' }))
    fireEvent.click(await screen.findByTestId('effect-setup-confirm'))
    expect(await screen.findByText('Setup failed (exit code 1).')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByTestId('effect-setup-dialog')).not.toBeInTheDocument())
  })

  it('renders nothing when correction is set up', () => {
    ;(audio as { effectState: string }).effectState = 'ready'
    render(<EffectSetupNotice />)
    expect(screen.queryByTestId('effect-setup-notice')).not.toBeInTheDocument()
    ;(audio as { effectState: string }).effectState = 'not_set_up'
  })
})
