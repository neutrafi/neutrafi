import { act, fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppLevel, AppsState } from '@/lib/appsApi'
import { STEPPED_ASIDE_REASON } from '@/lib/appsAccess'
import { AppsPage } from './AppsPage'

vi.mock('@/lib/appsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/appsApi')>()
  return {
    ...actual,
    getAppsState: vi.fn(),
    setAppLevel: vi.fn(),
    setAppMuted: vi.fn(),
    setDuckLevel: vi.fn(),
    setDuckingEnabled: vi.fn(),
    pinApp: vi.fn(),
    unpinApp: vi.fn(),
    hideApp: vi.fn(),
    unhideApp: vi.fn(),
    removeApp: vi.fn(),
  }
})

import * as appsApi from '@/lib/appsApi'

const chrome: AppLevel = {
  id: 'com.google.Chrome',
  name: 'Chrome',
  identifier: 'com.google.Chrome',
  initial: 'C',
  color: '#2F4A63',
  level: 80,
  muted: false,
  status: 'active',
  activity: 0,
  playing: true,
  pinned: false,
  changed: true,
}

const slack: AppLevel = {
  id: 'slack.exe',
  name: 'Slack',
  identifier: 'slack.exe',
  initial: 'S',
  color: '#4A2733',
  level: 40,
  muted: false,
  status: 'waiting',
  activity: 0,
  playing: false,
  pinned: true,
  changed: true,
}

function state(
  platform: AppsState['platform'],
  apps: AppLevel[],
  systemMixer: boolean,
  maxLevel: number,
): AppsState {
  return {
    platform,
    permission: 'granted',
    processingEnabled: true,
    duckingEnabled: true,
    duckLevel: 35,
    apps,
    hiddenApps: [],
    exclusions: [],
    capabilities: {
      perAppVolume: true,
      perAppMute: true,
      listProcesses: true,
      exclusions: false,
      exclusionsApplied: false,
      ducking: false,
      activityMeter: false,
      systemMixer,
      maxLevel,
      detail: null,
    },
  }
}

describe('AppsPage live reload and system mixer rows', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('keeps a dragged slider where the user left it through a reload', async () => {
    vi.useFakeTimers()
    const snapshot = state('mac', [chrome], false, 200)
    vi.mocked(appsApi.getAppsState).mockResolvedValue(snapshot)
    vi.mocked(appsApi.setAppLevel).mockResolvedValue(snapshot)
    render(<AppsPage />)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    const slider = screen.getByRole('slider', { name: 'Chrome level' })
    expect(slider).toHaveValue('80')
    fireEvent.change(slider, { target: { value: '40' } })
    expect(slider).toHaveValue('40')
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000)
    })
    expect(slider).toHaveValue('40')
    vi.useRealTimers()
  })

  it('disables controls for a listed app that does not play on a system mixer', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('win', [chrome, slack], true, 100))
    render(<AppsPage />)
    expect(await screen.findByRole('slider', { name: 'Slack level' })).toBeDisabled()
    expect(screen.getByRole('slider', { name: 'Slack level' })).toHaveValue('40')
    expect(screen.getByRole('button', { name: 'Mute Slack' })).toBeDisabled()
    expect(screen.getByRole('slider', { name: 'Chrome level' })).not.toBeDisabled()
    expect(screen.getByText(/system mixer does not expose them/i)).toBeInTheDocument()
    expect(screen.queryByText(/current tap does not expose them/i)).not.toBeInTheDocument()
  })

  it('shows why the running-app list could not refresh inside the picker', async () => {
    const snapshot = state('mac', [chrome], false, 200)
    vi.mocked(appsApi.getAppsState).mockResolvedValue(snapshot)
    render(<AppsPage />)
    // Add app is enabled before the first load runs: wait for it, or the load takes the error.
    await screen.findByText('1 app')
    const add = screen.getAllByRole('button', { name: 'Add app' })[0]
    // Set just before the click: the picker reads at once, before the page's 2 s refresh.
    vi.mocked(appsApi.getAppsState).mockRejectedValueOnce(new Error('apps service stopped'))
    fireEvent.click(add)

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not refresh the running apps: apps service stopped',
    )
  })

  it('pauses app controls with one note while Neutrafi is out of the audio path', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue({
      ...state('mac', [chrome], false, 100),
      steppedAside: true,
    })
    render(<AppsPage />)
    const notes = await screen.findAllByRole('note')
    const pausedNotes = notes.filter((note) =>
      /App controls are paused/.test(note.textContent ?? ''),
    )
    expect(pausedNotes).toHaveLength(1)
    expect(pausedNotes[0]).toHaveTextContent('Turn Correction on to use them.')
    expect(screen.getByRole('slider', { name: 'Chrome level' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Add app' })).toBeDisabled()
  })

  it('pauses the Exclusions controls with the same reason while Neutrafi is out of the path', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue({
      ...state('mac', [chrome], false, 100),
      steppedAside: true,
      exclusions: [{ id: 'reaper', name: 'REAPER', identifier: 'com.cockos.reaper' }],
    })
    render(<AppsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Exclusions' }))
    expect(screen.getByRole('button', { name: 'Exclude' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Exclude' })).toHaveAttribute(
      'title',
      STEPPED_ASIDE_REASON,
    )
    expect(screen.getByRole('button', { name: 'Logic Pro' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Remove REAPER exclusion' })).toBeDisabled()
    expect(
      screen
        .getAllByRole('note')
        .filter((note) => /App controls are paused/.test(note.textContent ?? '')),
    ).toHaveLength(1)
  })

  it('shows no stepped-aside note when Neutrafi is in the path', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [chrome], false, 100))
    render(<AppsPage />)
    expect(await screen.findByRole('slider', { name: 'Chrome level' })).not.toBeDisabled()
    expect(screen.queryByText(/out of the audio path/)).not.toBeInTheDocument()
  })
})
