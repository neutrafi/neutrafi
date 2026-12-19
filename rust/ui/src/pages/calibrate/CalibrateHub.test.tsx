import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { resetMockBackend } from '@/lib/mock'
import { saveMicLibrary } from '@/lib/micLibrary'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import { CalibrateHub } from './CalibrateHub'
import { createDraft, saveRefineRecord, saveRoomProfile } from '@/lib/survey'

function renderHub() {
  const onNavigate = vi.fn()
  const onDiscardDraft = vi.fn()
  render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={onDiscardDraft} />)
  return { onNavigate, onDiscardDraft }
}

beforeEach(() => {
  resetMockBackend()
  saveMicLibrary({ mics: [], defaultId: null })
  window.localStorage.removeItem(MIC_BY_DEVICE_KEY)
  window.localStorage.removeItem('neutrafi.survey.draft.v1')
})

describe('Calibrate start', () => {
  it('leads with the Calibrate speakers card and what you need', async () => {
    const user = userEvent.setup()
    const { onNavigate } = renderHub()

    expect(screen.getByRole('heading', { name: /^Calibrate$/ })).toBeInTheDocument()
    expect(
      screen.getByText(
        'Measure your speakers and room. Correction then aims for a target you choose.',
      ),
    ).toBeInTheDocument()

    const card = screen.getByTestId('hub-room')
    expect(screen.getByRole('heading', { name: 'Calibrate speakers' })).toBeInTheDocument()
    expect(card).toHaveTextContent(
      'Hold the mic at each speaker, set your level, then measure a few spots around your seat.',
    )
    expect(screen.getByText('What you need')).toBeInTheDocument()
    expect(screen.getByText('A measurement mic, or your phone')).toBeInTheDocument()
    expect(screen.getByText('Speakers at your usual volume')).toBeInTheDocument()
    expect(screen.getByText('A quiet room')).toBeInTheDocument()
    expect(
      screen.getByText('Your current Correction stays on until you apply a new one.'),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Calibrate speakers' }))
    expect(onNavigate).toHaveBeenCalledWith('survey')

    await user.click(screen.getByRole('button', { name: 'Try with a demo room' }))
    expect(onNavigate).toHaveBeenCalledWith('survey-demo')
  })

  it('on Linux says room measurement is unavailable and keeps the demo room', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    const user = userEvent.setup()
    const { onNavigate } = renderHub()
    expect(
      await screen.findByText(/Room measurement needs macOS 14.2 or newer\./),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'import a headphone profile' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Calibrate speakers' })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Try with a demo room' }))
    expect(onNavigate).toHaveBeenCalledWith('survey-demo')
    expect(screen.getByTestId('hub-tile-headphones')).toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('offers phone pairing from the phone card', async () => {
    const user = userEvent.setup()
    renderHub()

    const card = screen.getByTestId('hub-phone')
    expect(screen.getByRole('heading', { name: 'Use your phone as the mic' })).toBeInTheDocument()
    expect(card).toHaveTextContent('Optional')
    expect(card).toHaveTextContent(
      'A USB or interface mic works on its own. With your phone you can also follow each step from your seat.',
    )
    expect(card).toHaveTextContent('Local network only. Nothing is uploaded.')

    // The code shows in the card, not in a sheet, once the person asks for it.
    expect(screen.queryByTestId('phone-pairing-inline')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Pair phone' }))
    const inline = await screen.findByTestId('phone-pairing-inline')
    expect(inline).toHaveTextContent('Scan with Neutrafi Remote')
    expect(await screen.findByText(/Expires in/)).toBeInTheDocument()
    expect(screen.queryByTestId('phone-handoff-sheet')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Done' }))
    expect(screen.getByRole('button', { name: 'Pair phone' })).toBeInTheDocument()
  })
})

function saveProfile() {
  saveRoomProfile({
    version: 1,
    name: 'Den',
    points: 7,
    activePoints: 7,
    verifiedAt: Date.now(),
    rmsDb: 1.4,
    rt60S: 0.31,
    latencyMs: 2.1,
    safetyGainDb: -4.5,
    stale: false,
    profileId: 'room-den',
  })
}

describe('CalibrateHub Refine', () => {
  beforeEach(() => window.localStorage.clear())

  it('shows Refine on the room profile that kept its survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={async () => undefined} />)

    await user.click(screen.getByTestId('hub-refine'))
    expect(onNavigate).toHaveBeenCalledWith('survey-refine')
  })

  it('has no Refine when the profile kept no survey', () => {
    saveProfile()
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)
    expect(screen.queryByTestId('hub-refine')).toBeNull()
  })
})
