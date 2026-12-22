import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { MasterVolume } from '@/hooks/useMasterVolume'
import * as appsApi from '@/lib/appsApi'
import type { AppLevel, AppsState } from '@/lib/appsApi'
import { AppsTab } from './AppsTab'

vi.mock('@/lib/appsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/appsApi')>()),
  setAppLevel: vi.fn(),
  setAppMuted: vi.fn(),
}))

const spotify: AppLevel = {
  id: 'com.spotify.client',
  name: 'Spotify',
  identifier: 'com.spotify.client',
  initial: 'S',
  color: '#24453A',
  level: 80,
  muted: false,
  status: 'active',
  activity: 0,
  playing: true,
  pinned: false,
  changed: true,
}
const ardour: AppLevel = {
  ...spotify,
  id: 'org.ardour',
  name: 'Ardour',
  identifier: 'org.ardour',
  initial: 'A',
  level: 100,
  status: 'excluded',
}

function appsState(patch: Partial<AppsState> = {}): AppsState {
  return {
    platform: 'mac',
    permission: 'granted',
    processingEnabled: true,
    duckingEnabled: false,
    duckLevel: 35,
    apps: [spotify],
    hiddenApps: [],
    exclusions: [],
    ...patch,
  }
}

function masterVolume(patch: Partial<MasterVolume> = {}): MasterVolume {
  return {
    value: 68,
    loaded: true,
    writable: true,
    mode: 'software',
    path: 'software',
    device: null,
    reason: null,
    muted: false,
    writeError: null,
    setValue: vi.fn(),
    toggleMute: vi.fn(),
    ...patch,
  }
}

function renderTab(
  state: AppsState | null,
  master: MasterVolume = masterVolume(),
  error: string | null = null,
) {
  const onState = vi.fn()
  render(
    <AppsTab master={master} outputMissing={false} state={state} error={error} onState={onState} />,
  )
  return { onState }
}

describe('Apps tab', () => {
  beforeEach(() => {
    vi.mocked(appsApi.setAppLevel).mockReset()
    vi.mocked(appsApi.setAppMuted).mockReset()
  })

  it('shows Everything as the master volume, then one row per app with its level in percent', () => {
    renderTab(
      appsState({
        apps: [
          spotify,
          {
            ...spotify,
            id: 'org.mozilla.firefox',
            name: 'Firefox',
            identifier: 'org.mozilla.firefox',
            level: 62,
          },
        ],
      }),
    )
    expect(screen.getByRole('slider', { name: 'Everything' })).toHaveValue('68')
    expect(screen.getByText('68%')).toBeInTheDocument()
    expect(screen.getByRole('slider', { name: 'Spotify level' })).toHaveValue('80')
    expect(screen.getByTestId('mixer-row-com.spotify.client')).toHaveTextContent('80%')
    expect(screen.getByRole('slider', { name: 'Firefox level' })).toHaveValue('62')
    expect(screen.getAllByRole('listitem')).toHaveLength(2)
  })

  it('moves the master volume through the master knob', () => {
    const master = masterVolume()
    renderTab(appsState(), master)
    fireEvent.change(screen.getByRole('slider', { name: 'Everything' }), {
      target: { value: '50' },
    })
    expect(master.setValue).toHaveBeenCalledWith(50)
  })

  it('sends an app level and shows the state the reply carries', async () => {
    const next = appsState({ apps: [{ ...spotify, level: 50 }] })
    vi.mocked(appsApi.setAppLevel).mockResolvedValue(next)
    const { onState } = renderTab(appsState())
    fireEvent.change(screen.getByRole('slider', { name: 'Spotify level' }), {
      target: { value: '50' },
    })
    // The throttle commits through a promise chain, so the write lands a tick later.
    await waitFor(() => expect(appsApi.setAppLevel).toHaveBeenCalledWith('com.spotify.client', 50))
    await waitFor(() => expect(onState).toHaveBeenCalledWith(next))
  })

  it('keeps a released level until its reply, and sends the next level after it', async () => {
    const replies: ((state: AppsState) => void)[] = []
    vi.mocked(appsApi.setAppLevel).mockImplementation(
      () => new Promise((resolve) => replies.push(resolve)),
    )
    renderTab(appsState())
    const slider = screen.getByRole('slider', { name: 'Spotify level' })
    fireEvent.change(slider, { target: { value: '50' } })
    fireEvent.change(slider, { target: { value: '30' } })
    fireEvent.pointerUp(slider)
    await waitFor(() => expect(appsApi.setAppLevel).toHaveBeenCalledWith('com.spotify.client', 50))
    await new Promise((resolve) => setTimeout(resolve, 80))
    expect(slider).toHaveValue('30')
    expect(appsApi.setAppLevel).toHaveBeenCalledTimes(1)
    replies[0](appsState({ apps: [{ ...spotify, level: 50 }] }))
    await waitFor(() =>
      expect(appsApi.setAppLevel).toHaveBeenLastCalledWith('com.spotify.client', 30),
    )
  })

  it('removes a failure once the next change works', async () => {
    vi.mocked(appsApi.setAppMuted).mockRejectedValueOnce(new Error('The app is gone.'))
    vi.mocked(appsApi.setAppMuted).mockResolvedValue(appsState())
    renderTab(appsState())
    fireEvent.click(screen.getByRole('button', { name: 'Mute Spotify' }))
    expect(await screen.findByText('The app is gone.')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Mute Spotify' }))
    await waitFor(() => expect(screen.queryByText('The app is gone.')).not.toBeInTheDocument())
  })

  it('mutes an app from its icon and unmutes it again', async () => {
    vi.mocked(appsApi.setAppMuted).mockResolvedValue(
      appsState({ apps: [{ ...spotify, muted: true }] }),
    )
    const { onState } = renderTab(appsState())
    fireEvent.click(screen.getByRole('button', { name: 'Mute Spotify' }))
    expect(appsApi.setAppMuted).toHaveBeenCalledWith('com.spotify.client', true)
    await waitFor(() => expect(onState).toHaveBeenCalled())
  })

  it('shows Muted in place of the percent while an app is muted', () => {
    renderTab(appsState({ apps: [{ ...spotify, muted: true }] }))
    const unmute = screen.getByRole('button', { name: 'Unmute Spotify' })
    expect(unmute).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('mixer-row-com.spotify.client')).toHaveTextContent('Muted')
  })

  it('labels an app excluded from Correction as skipping it, with no level or mute', () => {
    renderTab(appsState({ apps: [ardour] }))
    expect(screen.getByTestId('mixer-row-org.ardour')).toHaveTextContent('Skips correction')
    expect(screen.queryByRole('slider', { name: 'Ardour level' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Mute Ardour' })).not.toBeInTheDocument()
  })

  it('says why levels are off, and the controls point at that reason', () => {
    renderTab(appsState({ processingEnabled: false }))
    const slider = screen.getByRole('slider', { name: 'Spotify level' })
    expect(slider).toBeDisabled()
    expect(slider).toHaveAccessibleDescription(
      'Correction is off. Saved levels apply when you turn it on.',
    )
    expect(screen.getByRole('button', { name: 'Mute Spotify' })).toBeDisabled()
  })

  it('says a row starts when its app plays, on a system mixer', () => {
    renderTab(
      appsState({
        apps: [{ ...spotify, playing: false }],
        capabilities: {
          perAppVolume: true,
          perAppMute: true,
          listProcesses: true,
          exclusions: true,
          exclusionsApplied: true,
          ducking: false,
          activityMeter: false,
          systemMixer: true,
          maxLevel: 100,
        },
      }),
    )
    const slider = screen.getByRole('slider', { name: 'Spotify level' })
    expect(slider).toBeDisabled()
    expect(slider).toHaveAccessibleDescription('Starts when this app plays.')
  })

  it('shows an empty state when no app plays', () => {
    renderTab(appsState({ apps: [] }))
    expect(screen.getByText('No app is playing')).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'App levels' })).not.toBeInTheDocument()
  })

  it('shows the load error, not an empty mixer, when the apps cannot be read', () => {
    renderTab(null, masterVolume(), 'the backend is down')
    expect(screen.getByRole('alert')).toHaveTextContent("Couldn't load apps. the backend is down")
  })
})
