import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend, resetOutputsMock } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import * as outputsApi from '@/lib/outputsApi'

import { PopoverPage, popoverStatus } from './PopoverPage'

const ROOM = { plays: 'Studio room' }
const ORIGINAL = { plays: 'Original sound' }

describe('PopoverPage', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('maps processing and output state to the header status', () => {
    const on = { enabled: true, bypassed: false, running: true, ...ROOM }
    const idle = { ...on, running: false }
    expect(popoverStatus(on, { outputMissing: true })).toEqual({
      label: 'Output missing',
      tone: 'danger',
    })
    expect(popoverStatus(idle, { starting: true })).toEqual({
      label: 'Not running',
      tone: 'warning',
    })
    expect(popoverStatus(on)).toEqual({ label: 'On · Studio room', tone: 'live' })
    expect(popoverStatus({ ...on, bypassed: true, ...ORIGINAL })).toEqual({
      label: 'Bypassed · Original sound',
      tone: 'bypassed',
    })
    expect(popoverStatus(on, { starting: true }).label).toBe('Starting…')
    // Bypass only matters while audio runs through the chain.
    expect(popoverStatus({ ...idle, bypassed: true }).label).toBe('Not running')
    expect(popoverStatus({ ...idle, enabled: false, ...ORIGINAL })).toEqual({
      label: 'Off · Original sound',
      tone: 'danger',
    })
  })

  it('is not live while Neutrafi is off or stopped, though audio runs', () => {
    const running = { enabled: false, bypassed: false, running: true, ...ORIGINAL }
    expect(popoverStatus(running)).toEqual({ label: 'Off · Original sound', tone: 'danger' })
    expect(popoverStatus({ ...running, enabled: true, faulted: true })).toEqual({
      label: 'Stopped',
      tone: 'danger',
    })
  })

  it('shows a red Clip while the clip latch holds, below output missing and starting', () => {
    const on = { enabled: true, bypassed: false, running: true, ...ROOM }
    const clipped = true
    expect(popoverStatus(on, { clipped })).toEqual({ label: 'Clip', tone: 'danger' })
    expect(popoverStatus({ ...on, bypassed: true }, { clipped }).label).toBe('Clip')
    expect(popoverStatus(on, { clipped, outputMissing: true }).label).toBe('Output missing')
    expect(popoverStatus(on, { clipped, starting: true }).label).toBe('Starting…')
    // A latch that outlives the tap does not claim clipping.
    expect(popoverStatus({ ...on, running: false }, { clipped }).label).toBe('Not running')
  })

  it('keeps Open Neutrafi and Close reachable and shows the status', async () => {
    render(<PopoverPage />)
    expect(screen.getByRole('button', { name: 'Close popover' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Settings' })).toBeInTheDocument()
    const status = await screen.findByTestId('switch-status')
    await waitFor(() => expect(status).toHaveTextContent(/Not running/))
    expect(screen.getByRole('list', { name: 'Signal path' })).toHaveTextContent(/Correction off/)
    fireEvent.click(await screen.findByTestId('audio-start'))
    await waitFor(() => expect(status).toHaveTextContent('On · Studio room'))
    expect(screen.getByTestId('status-badge')).toHaveTextContent('On · Studio room')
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

    const toggle = screen.getByRole('switch', { name: 'Neutrafi' })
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
      expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Nothing to change'),
    )
    expect(path).toHaveTextContent(/Correction off/)

    // Without a correction the words name the target, the EQ or both, as in Rust.
    mockState.target = { preset: 'preference' }
    expect((await api.getCorrection()).plays).toBe('Target only')
    mockState.settings.graphic.bandsDb[3] = 2
    expect((await api.getCorrection()).plays).toBe('EQ and Target')
  })

  it('does not call the output missing when the outputs could not be read', async () => {
    vi.spyOn(outputsApi, 'getOutputsState').mockRejectedValue(new Error('busy'))
    render(<PopoverPage />)
    await waitFor(() =>
      expect(screen.getByTestId('popover-output')).toHaveTextContent("Couldn't load outputs"),
    )
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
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
