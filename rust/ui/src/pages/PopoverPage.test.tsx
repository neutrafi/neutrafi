import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import * as api from '@/lib/api'
import type { AppsState } from '@/lib/appsApi'
import { defaultBand, defaultSettings } from '@/lib/eq'
import { mockSetCorrectionFault, resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import type { GlobalEq } from '@/types'
import {
  PopoverPage,
  appsActive,
  litStages,
  outputLine,
  popoverStatus,
  safeActive,
  eqActive,
} from './PopoverPage'

const IDLE = { apps: false, correction: false, eq: false, safety: false }

function appsState(patch: Partial<AppsState> = {}): AppsState {
  return {
    platform: 'mac',
    permission: 'granted',
    processingEnabled: true,
    duckingEnabled: false,
    duckLevel: 35,
    apps: [
      {
        id: 'com.spotify.client',
        name: 'Spotify',
        identifier: 'com.spotify.client',
        initial: 'S',
        color: '#24453A',
        level: 100,
        muted: false,
        status: 'active',
        activity: 0,
        playing: true,
        pinned: false,
        changed: true,
      },
    ],
    hiddenApps: [],
    exclusions: [],
    ...patch,
  }
}

describe('PopoverPage', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  it('renders the dense console: knob, correction, profile, output and Open Neutrafi', async () => {
    render(<PopoverPage />)
    const popover = screen.getByTestId('dense-popover')
    expect(within(popover).getByRole('slider', { name: 'Master volume' })).toBeInTheDocument()
    expect(await screen.findByRole('switch', { name: 'Correction' })).toBeInTheDocument()
    expect(screen.getByTestId('bypass-button')).toHaveTextContent('Hold to bypass')
    expect(screen.getByRole('button', { name: 'Open Neutrafi' })).toBeInTheDocument()
    expect(await screen.findByTestId('popover-output')).toHaveTextContent('Main Output')
    expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room')
    // Processing is idle in the mock backend.
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
    expect(screen.getByTestId('status-badge')).toHaveAttribute('data-tone', 'warning')
  })

  it('switching profile from the chip activates it in the backend', async () => {
    render(<PopoverPage />)
    const chip = await screen.findByTestId('profile-chip')
    await waitFor(() => expect(chip).toHaveTextContent('Studio room'))
    fireEvent.click(chip)
    const list = await api.profileList()
    const other = list.profiles.find((profile) => profile.id !== list.activeId)
    expect(other).toBeDefined()
    fireEvent.click(await screen.findByRole('menuitemradio', { name: new RegExp(other!.name) }))
    await waitFor(async () => expect((await api.profileList()).activeId).toBe(other!.id))
    await waitFor(() => expect(chip).toHaveTextContent(other!.name))
  })

  it('maps processing and output state to the header status word', () => {
    expect(popoverStatus(true, true, false)).toEqual({ label: 'Output missing', tone: 'danger' })
    expect(popoverStatus(false, false, true)).toEqual({ label: 'Not running', tone: 'warning' })
    expect(popoverStatus(false, true, false)).toEqual({ label: 'Live', tone: 'live' })
    expect(popoverStatus(false, true, false, true)).toEqual({ label: 'Bypassed', tone: 'bypassed' })
    expect(popoverStatus(false, true, true).label).toBe('Starting…')
    // Bypass only matters while audio runs through the chain.
    expect(popoverStatus(false, false, false, true)).toEqual({
      label: 'Not running',
      tone: 'warning',
    })
    expect(popoverStatus(false, false, false, false, false, false)).toEqual({
      label: 'Correction off',
      tone: 'danger',
    })
  })

  it('shows a red Clip while the clip latch holds, below output missing and starting', () => {
    expect(popoverStatus(false, true, false, false, true)).toEqual({
      label: 'Clip',
      tone: 'danger',
    })
    expect(popoverStatus(false, true, false, true, true).label).toBe('Clip')
    expect(popoverStatus(true, true, false, false, true).label).toBe('Output missing')
    expect(popoverStatus(false, true, true, false, true).label).toBe('Starting…')
    // A latch that outlives the tap does not claim clipping.
    expect(popoverStatus(false, false, false, false, true).label).toBe('Not running')
  })

  it('lights Output while audio flows and each stage only while it acts', () => {
    expect([...litStages(true, { ...IDLE, correction: true })].sort()).toEqual([
      'Correction',
      'Output',
    ])
    expect([...litStages(true, IDLE)]).toEqual(['Output'])
    expect(
      [...litStages(true, { apps: true, correction: true, eq: true, safety: true })].sort(),
    ).toEqual(['Apps', 'Correction', 'EQ', 'Output', 'Safety'])
    expect(litStages(false, { apps: true, correction: true, eq: true, safety: true }).size).toBe(0)
  })

  it('lights Apps for a per-app level, mute or ducking the engine applies', () => {
    expect(appsActive(null)).toBe(false)
    expect(appsActive(appsState())).toBe(false)
    const [app] = appsState().apps
    expect(appsActive(appsState({ apps: [{ ...app, level: 60 }] }))).toBe(true)
    expect(appsActive(appsState({ apps: [{ ...app, muted: true }] }))).toBe(true)
    expect(appsActive(appsState({ duckingEnabled: true }))).toBe(true)
    expect(appsActive(appsState({ duckingEnabled: true, duckLevel: 100 }))).toBe(false)
    // Excluded apps bypass the engine; levels the engine cannot apply do not count.
    expect(appsActive(appsState({ apps: [{ ...app, level: 60, status: 'excluded' }] }))).toBe(false)
    const noGain = {
      perAppVolume: false,
      perAppMute: false,
      listProcesses: true,
      exclusions: true,
      exclusionsApplied: true,
      ducking: false,
      activityMeter: false,
      systemMixer: false,
      maxLevel: 200,
    }
    expect(
      appsActive(
        appsState({
          apps: [{ ...app, level: 60, muted: true }],
          duckingEnabled: true,
          capabilities: noGain,
        }),
      ),
    ).toBe(false)
  })

  it('lights EQ only for an enabled user EQ that changes the sound', () => {
    const flat: GlobalEq = defaultSettings()
    expect(eqActive(null)).toBe(false)
    expect(eqActive(flat)).toBe(false)
    const graphic = {
      ...flat,
      graphic: { enabled: true, bandsDb: flat.graphic.bandsDb.map((_, i) => (i === 3 ? 2 : 0)) },
    }
    expect(eqActive(graphic)).toBe(true)
    expect(eqActive({ ...graphic, enabled: false })).toBe(false)
    const band = { ...defaultBand(), gainDb: -3, enabled: true }
    expect(eqActive({ ...flat, parametric: { enabled: true, bands: [band] } })).toBe(true)
    expect(
      eqActive({ ...flat, parametric: { enabled: true, bands: [{ ...band, gainDb: 0 }] } }),
    ).toBe(false)
    expect(eqActive({ ...flat, parametric: { enabled: false, bands: [band] } })).toBe(false)
    expect(
      eqActive({
        ...flat,
        parametric: { enabled: true, bands: [{ ...band, kind: 'highPass', gainDb: 0 }] },
      }),
    ).toBe(true)
  })

  it('lights Safety while the automatic headroom reduces the level', () => {
    expect(safeActive(null)).toBe(false)
    expect(safeActive(0)).toBe(false)
    expect(safeActive(-0.01)).toBe(false)
    expect(safeActive(-2.4)).toBe(true)
  })

  it('names the volume path on the output line', () => {
    expect(outputLine('Audient iD14', 'usb')).toBe('Audient iD14 · USB volume')
    expect(outputLine('Studio Display', 'hardware')).toBe('Studio Display · hardware volume')
    expect(outputLine('Main Output', 'software')).toBe('Main Output · software volume')
  })

  it('keeps Open Neutrafi and Close reachable and shows the correction state', async () => {
    render(<PopoverPage />)
    expect(screen.getByRole('button', { name: 'Close popover' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Settings' })).toBeInTheDocument()
    const status = await screen.findByTestId('correction-status')
    await waitFor(() => expect(status).toHaveTextContent(/Not running/))
    expect(screen.getByRole('list', { name: 'Signal path' })).toHaveTextContent(/Correction off/)
    fireEvent.click(await screen.findByTestId('audio-start'))
    await waitFor(() => expect(status).toHaveTextContent(/Correction on/))
    expect(screen.getByTestId('status-badge')).toHaveTextContent(/Live/)
    expect(screen.getByRole('list', { name: 'Signal path' })).toHaveTextContent(/Correction on/)
  })

  it('says Stopped, not Correction on, after a correction fault, with the reason and a restart', async () => {
    mockSetCorrectionFault(true)
    render(<PopoverPage />)
    fireEvent.click(await screen.findByTestId('audio-start'))
    const status = screen.getByTestId('correction-status')
    await waitFor(() => expect(status).toHaveTextContent(/Stopped/))
    expect(status).not.toHaveTextContent(/Correction on/)
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Correction stopped after an internal error',
    )
    expect(screen.getByTestId('correction-restart')).toHaveTextContent('Restart correction')
  })

  it('says why Bypass is unavailable while Correction is off', async () => {
    render(<PopoverPage />)
    const toggle = await screen.findByRole('switch', { name: 'Correction' })
    if (toggle.getAttribute('aria-checked') === 'true') fireEvent.click(toggle)
    await waitFor(() => expect(screen.getByTestId('bypass-button')).toBeDisabled())
    expect(screen.getByText('Turn Correction on to bypass.')).toBeInTheDocument()
  })

  it('Measure opens the measurement directly when no room profile is saved', async () => {
    window.localStorage.removeItem('neutrafi.survey.room-profile.v1')
    window.history.replaceState(null, '', '/popover')
    render(<PopoverPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Measure' }))
    await waitFor(() => expect(window.location.pathname).toBe('/calibrate/survey'))
    expect(window.location.search).toBe('?mode=new')
  })
})
