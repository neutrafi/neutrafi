import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { OutputsState, OutputRoute, AudioDevice } from '@/lib/outputsApi'
import { GroupsView } from './GroupsView'

const deviceA: AudioDevice = {
  id: 'dev-a',
  name: 'Desk DAC',
  kind: 'output',
  transport: 'usb',
  sampleRate: 96_000,
  volume: 'hardware',
  connected: true,
  channels: 2,
  defaultProfileId: null,
}

const deviceB: AudioDevice = {
  id: 'dev-b',
  name: 'Built-in Speakers',
  kind: 'output',
  transport: 'builtin',
  sampleRate: 48_000,
  volume: 'hardware',
  connected: true,
  channels: 2,
  defaultProfileId: null,
}

const routes: OutputRoute[] = [
  {
    id: 'route-a',
    name: 'Desk out',
    deviceId: 'dev-a',
    leftChannel: 1,
    rightChannel: 2,
    mode: 'stereo',
    trimDb: 0,
    balance: 0,
  },
  {
    id: 'route-b',
    name: 'Built-in out',
    deviceId: 'dev-b',
    leftChannel: 1,
    rightChannel: 2,
    mode: 'stereo',
    trimDb: 0,
    balance: 0,
  },
]

function state(): OutputsState {
  return {
    platform: 'mac',
    devices: [deviceA, deviceB],
    routes,
    groups: [
      {
        id: 'group-desk',
        name: 'Desk pair',
        sampleRate: 96_000,
        destinations: [
          { routeId: 'route-a', muted: false, trimDb: 0 },
          { routeId: 'route-b', muted: false, trimDb: 0 },
        ],
        playing: false,
        error: { rates: [96_000, 48_000] },
      },
    ],
    profiles: [],
    activeOutputId: 'dev-a',
    activeRouteId: 'route-a',
    abPair: [],
    followSystemOutput: true,
    fallback: 'system',
    priority: [],
    returnWhenReappears: false,
    surveyActive: false,
    capabilities: {
      defaultOutput: true,
      sampleRateChange: true,
      volume: true,
      mute: true,
      groups: true,
      groupPlayback: true,
      notifications: true,
    },
  }
}

describe('GroupsView clock mismatch banner', () => {
  it('names the group and the actual rates that disagree', () => {
    render(
      <GroupsView
        state={state()}
        onState={vi.fn()}
        onNotice={vi.fn()}
        onReload={vi.fn(async () => {})}
      />,
    )
    const banner = screen
      .getAllByRole('alert')
      .find((element) => element.textContent?.includes('Devices disagree'))
    expect(banner).toBeDefined()
    expect(banner).toHaveTextContent('Desk pair')
    expect(banner).toHaveTextContent('96.0 kHz')
    expect(banner).toHaveTextContent('48.0 kHz')
    expect(banner).not.toHaveTextContent('44.1 kHz')
  })
})
