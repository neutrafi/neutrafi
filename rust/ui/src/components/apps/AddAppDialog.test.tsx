import { render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { AppLevel, AppsState, RunningApp } from '@/lib/appsApi'
import { AddAppDialog } from './AddAppDialog'

const capabilities: AppsState['capabilities'] = {
  perAppVolume: true,
  perAppMute: true,
  listProcesses: true,
  exclusions: true,
  exclusionsApplied: true,
  ducking: true,
  activityMeter: false,
  systemMixer: false,
  maxLevel: 200,
  detail: null,
}

function app(identifier: string, name: string, pinned: boolean): AppLevel {
  return {
    id: identifier,
    name,
    identifier,
    initial: name.charAt(0).toUpperCase(),
    color: '#2F4A63',
    level: 100,
    muted: false,
    status: 'active',
    activity: 0,
    playing: true,
    pinned,
    changed: false,
  }
}

function state(apps: AppLevel[], runningApps: RunningApp[]): AppsState {
  return {
    platform: 'mac',
    permission: 'granted',
    processingEnabled: true,
    duckingEnabled: true,
    duckLevel: 35,
    apps,
    hiddenApps: [],
    exclusions: [],
    runningApps,
    capabilities,
  }
}

const chrome = app('com.google.Chrome', 'Chrome', true)
const spotify = app('com.spotify.client', 'Spotify', false)
const running = (entry: AppLevel): RunningApp => ({
  name: entry.name,
  identifier: entry.identifier,
  initial: entry.initial,
  color: entry.color,
})

describe('AddAppDialog running list', () => {
  it('lists playing apps that are not pinned yet', () => {
    render(
      <AddAppDialog
        state={state([chrome], [running(chrome), running(spotify)])}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )
    const list = screen.getByRole('list', { name: 'Running applications' })
    expect(within(list).getByText('Spotify')).toBeInTheDocument()
    expect(within(list).queryByText('Chrome')).not.toBeInTheDocument()
  })

  it('says every playing app is pinned when none are left', () => {
    render(
      <AddAppDialog
        state={state(
          [chrome, { ...spotify, pinned: true }],
          [running(chrome), running({ ...spotify, pinned: true })],
        )}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )
    expect(screen.getByText('Every playing app is already pinned.')).toBeInTheDocument()
  })

  it('says no apps are playing only when nothing plays', () => {
    render(<AddAppDialog state={state([chrome], [])} onClose={vi.fn()} onAdded={vi.fn()} />)
    expect(screen.getByText(/No apps are playing audio right now/)).toBeInTheDocument()
  })
})
