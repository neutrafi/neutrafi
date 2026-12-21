import { render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppLevel, AppsState } from '@/lib/appsApi'
import { AppsPage } from './AppsPage'

vi.mock('@/lib/appsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/appsApi')>()
  return { ...actual, getAppsState: vi.fn() }
})

import * as appsApi from '@/lib/appsApi'

const chrome: AppLevel = {
  id: 'chrome.exe',
  name: 'Chrome',
  identifier: 'chrome.exe',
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

describe('AppsPage system mixer paused rows', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('says why a listed app that is not playing has disabled controls', async () => {
    const state: AppsState = {
      platform: 'win',
      permission: 'granted',
      processingEnabled: true,
      duckingEnabled: false,
      duckLevel: 35,
      apps: [chrome, slack],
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
        systemMixer: true,
        maxLevel: 100,
        detail: null,
      },
    }
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state)
    render(<AppsPage />)
    const slider = await screen.findByRole('slider', { name: 'Slack level' })
    expect(slider).toBeDisabled()
    expect(slider.closest('li')).toHaveTextContent(/this app plays/i)
  })
})
