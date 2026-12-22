import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import * as api from '@/lib/api'
import type { AppsState } from '@/lib/appsApi'
import { defaultBand, defaultSettings } from '@/lib/eq'
import { resetMockBackend, resetOutputsMock } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'

import type { GlobalEq } from '@/types'
import {
  PopoverPage,
  appsActive,
  eqActive,
  litStages,
  popoverStatus,
  safeActive,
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

  it('lights Correction and EQ only while the sound goes through them', async () => {
    const eq = defaultSettings()
    eq.graphic.bandsDb[3] = 2
    mockState.settings = eq
    mockState.audioRunning = true
    const lit = () =>
      within(screen.getByRole('list', { name: 'Signal path' }))
        .getAllByRole('listitem')
        .map((item) => item.textContent)
        .filter((text) => text?.endsWith(' on'))
    render(<PopoverPage />)
    await waitFor(() => expect(lit()).toEqual(expect.arrayContaining(['Correction on', 'EQ on'])))

    const toggle = screen.getByRole('switch', { name: /Correction/ })
    fireEvent.click(toggle)
    await waitFor(() => expect(lit()).not.toContain('EQ on'))
    expect(lit()).not.toContain('Correction on')
  })

  it('follows an EQ change made in another window', async () => {
    mockState.audioRunning = true
    render(<PopoverPage />)
    const path = screen.getByRole('list', { name: 'Signal path' })
    await waitFor(() => expect(path).toHaveTextContent(/Output on/))
    expect(path).toHaveTextContent(/EQ off/)
    const eq = defaultSettings()
    eq.graphic.bandsDb[3] = 2
    await act(async () => {
      await api.setSettings(eq)
    })
    await waitFor(() => expect(path).toHaveTextContent(/EQ on/))
  })

  it('does not light Correction for a profile without filters', async () => {
    mockState.correction.design = { enabled: true, source: 'none', bands: [], preampDb: 0 }
    mockState.audioRunning = true
    render(<PopoverPage />)
    const path = screen.getByRole('list', { name: 'Signal path' })
    await waitFor(() => expect(path).toHaveTextContent(/Output on/))
    await waitFor(() =>
      expect(screen.getByTestId('correction-status')).toHaveTextContent(/Correction on/),
    )
    expect(path).toHaveTextContent(/Correction off/)
  })

  it('keeps the header status and the footer buttons on every tab', async () => {
    render(<PopoverPage />)
    expect(screen.getByRole('button', { name: 'Open Neutrafi' })).toBeInTheDocument()
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
    expect(screen.getByTestId('status-badge')).toHaveAttribute('data-tone', 'warning')
    fireEvent.click(screen.getByRole('tab', { name: 'Device' }))
    expect(screen.getByRole('button', { name: 'Open Neutrafi' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Settings' })).toBeInTheDocument()
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running')
  })

  it('switches tabs with the arrow, Home and End keys, like the app tabs', () => {
    render(<PopoverPage />)
    const sound = screen.getByRole('tab', { name: 'Sound' })
    expect(sound).toHaveAttribute('aria-selected', 'true')
    expect(sound).toHaveAttribute('tabindex', '0')
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', 'popover-tab-sound')

    fireEvent.keyDown(sound, { key: 'ArrowRight' })
    const apps = screen.getByRole('tab', { name: 'Apps' })
    expect(apps).toHaveAttribute('aria-selected', 'true')
    expect(apps).toHaveFocus()
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', 'popover-tab-apps')

    fireEvent.keyDown(apps, { key: 'ArrowDown' })
    const device = screen.getByRole('tab', { name: 'Device' })
    expect(device).toHaveAttribute('aria-selected', 'true')
    expect(device).toHaveFocus()

    // The last tab wraps to the first with the right arrow.
    fireEvent.keyDown(device, { key: 'ArrowRight' })
    expect(screen.getByRole('tab', { name: 'Sound' })).toHaveAttribute('aria-selected', 'true')

    fireEvent.keyDown(screen.getByRole('tab', { name: 'Sound' }), { key: 'End' })
    expect(screen.getByRole('tab', { name: 'Device' })).toHaveAttribute('aria-selected', 'true')
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Device' }), { key: 'Home' })
    expect(screen.getByRole('tab', { name: 'Sound' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByTestId('dense-popover')).toBeInTheDocument()
  })
})
