import type { Platform } from '../platform'
import type {
  AudioDevice,
  OutputGroup,
  OutputRoute,
  OutputsScenario,
  OutputsState,
  PriorityOutput,
  ProfileChoice,
  RouteDraft,
} from '../outputsApi'
import type { FallbackPolicy } from '../outputsApi'
import { getOutputFormat, setBitDepth, setBufferFrames } from './outputsFormat'
import { loadMockConfig, saveMockConfig } from './mockConfig'
import {
  changeSampleRate,
  deleteRoute,
  saveRoute,
  selectOutput,
  setActiveRoute,
  setDefaultProfile,
  setFallback,
  setFollowSystemOutput,
  setPriority,
  setReturnWhenReappears,
} from './outputsRoutes'
import {
  createGroup,
  deleteGroup,
  setAbPair,
  setGroupDestinationMuted,
  setGroupDestinationTrim,
  setGroupPlaying,
  switchAb,
} from './outputsGroups'
import {
  getOutputsState,
  getSoftwareVolume,
  setDeviceMute,
  setDeviceVolume,
  setSoftwareVolume,
} from './outputsState'

export const SAMPLE_RATES = [44_100, 48_000, 88_200, 96_000, 192_000] as const
const PROFILES: ProfileChoice[] = [
  { id: 'studio', name: 'Studio room' },
  { id: 'flat', name: 'Flat' },
  { id: 'headphones', name: 'Headphones' },
]

interface DeviceSet {
  devices: AudioDevice[]
  activeOutputId: string
  activeRouteId: string
}

function devicesFor(platform: Platform): DeviceSet {
  const builtinName =
    platform === 'win'
      ? 'Speakers (Realtek)'
      : platform === 'linux'
        ? 'Built-in Audio Analog Stereo'
        : 'MacBook Pro Speakers'
  const hdmiName = platform === 'win' ? 'HDMI Output' : 'HDMI Display Audio'
  return {
    activeOutputId: 'out-main',
    activeRouteId: 'route-main',
    devices: [
      {
        id: 'out-main',
        name: 'Main Output',
        kind: 'output',
        transport: 'usb',
        sampleRate: 48_000,
        volume: 'hardware',
        connected: true,
        channels: 8,
        defaultProfileId: 'studio',
        volumeLevel: 0.68,
        volumeWritable: true,
        muteWritable: true,
        muted: false,
        sampleRates: [44_100, 48_000, 88_200, 96_000, 192_000],
        defaultOutput: true,
        capabilities: { volume: true, mute: true, sampleRate: true, defaultOutput: true },
      },
      {
        id: 'out-builtin',
        name: builtinName,
        kind: 'output',
        transport: 'builtin',
        sampleRate: 48_000,
        volume: 'software',
        connected: true,
        channels: 2,
        defaultProfileId: null,
        volumeLevel: 0.5,
        volumeWritable: false,
        muteWritable: false,
        muted: false,
        sampleRates: [44_100, 48_000],
        defaultOutput: false,
        capabilities: { volume: false, mute: false, sampleRate: true, defaultOutput: true },
      },
      {
        id: 'out-hdmi',
        name: hdmiName,
        kind: 'output',
        transport: 'hdmi',
        sampleRate: 48_000,
        volume: 'software',
        connected: true,
        channels: 2,
        defaultProfileId: null,
        volumeLevel: 0.4,
        volumeWritable: false,
        muteWritable: false,
        muted: false,
        sampleRates: [44_100, 48_000],
        defaultOutput: false,
        capabilities: { volume: false, mute: false, sampleRate: true, defaultOutput: true },
      },
      {
        id: 'in-volt',
        name: platform === 'mac' ? 'Volt 2 Input' : 'USB Microphone Input',
        kind: 'input',
        transport: 'usb',
        sampleRate: 48_000,
        volume: 'software',
        connected: true,
        channels: 2,
        defaultProfileId: null,
        capabilities: { volume: false, mute: false, sampleRate: false, defaultOutput: false },
      },
    ],
  }
}

function seedRoutes(unavailable = false): OutputRoute[] {
  return [
    {
      id: 'route-main',
      name: 'Main Monitors',
      deviceId: 'out-main',
      leftChannel: 1,
      rightChannel: 2,
      mode: 'stereo',
      trimDb: 0,
      balance: 0,
      unavailable,
    },
    {
      id: 'route-near',
      name: 'Nearfields',
      deviceId: 'out-main',
      leftChannel: 3,
      rightChannel: 4,
      mode: 'swap',
      trimDb: -1,
      balance: -10,
      unavailable,
    },
    {
      id: 'route-cue',
      name: 'Cue Mix',
      deviceId: 'out-main',
      leftChannel: 5,
      rightChannel: 6,
      mode: 'stereo',
      trimDb: -3,
      balance: 0,
      unavailable,
    },
  ]
}

function seedGroups(scenario: OutputsScenario): OutputGroup[] {
  return [
    {
      id: 'group-studio',
      name: 'Studio pair',
      sampleRate: 48_000,
      destinations: [
        { routeId: 'route-main', muted: false, trimDb: 0 },
        { routeId: 'route-near', muted: false, trimDb: -1 },
      ],
      playing: true,
      ...(scenario === 'group-error'
        ? { error: { rates: [48_000, 44_100] as [number, number] } }
        : {}),
    },
  ]
}

export function seed(platform: Platform, scenario: OutputsScenario): OutputsState {
  const base: OutputsState = {
    platform,
    devices: [],
    routes: [],
    groups: [],
    profiles: PROFILES.map((entry) => ({ ...entry })),
    activeOutputId: null,
    activeRouteId: null,
    abPair: ['route-main', 'route-near'],
    followSystemOutput: true,
    fallback: 'system',
    priority: [],
    returnWhenReappears: false,
    surveyActive: scenario === 'survey',
    capabilities: {
      defaultOutput: true,
      sampleRateChange: platform === 'mac',
      volume: true,
      mute: true,
      groups: platform === 'mac',
      groupPlayback: platform === 'mac',
      notifications: true,
    },
  }

  if (scenario === 'empty') return base

  const set = devicesFor(platform)
  if (scenario === 'missing') {
    const missing = set.devices.map((device) =>
      device.id === 'out-main' ? { ...device, connected: false } : device,
    )
    return {
      ...base,
      devices: missing,
      routes: seedRoutes(true),
      groups: [],
      activeOutputId: 'out-builtin',
      activeRouteId: 'route-main',
      abPair: ['route-main', 'route-near'],
    }
  }

  return {
    ...base,
    devices: set.devices,
    routes: seedRoutes(false),
    groups: seedGroups(scenario),
    activeOutputId: set.activeOutputId,
    activeRouteId: set.activeRouteId,
  }
}

/** The preview keeps the setting in its saved config; it never steps aside. */
function setBitPerfectWhenOff(enabled: boolean): void {
  const config = loadMockConfig()
  saveMockConfig({ ...config, outputs: { ...config.outputs, bit_perfect_when_off: enabled } })
}

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const outputsCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  outputs_state: () => getOutputsState(),
  outputs_select_device: (args) => selectOutput(String(args.id)),
  outputs_set_default_profile: (args) =>
    setDefaultProfile(String(args.deviceId), (args.profileId as string | null) ?? null),
  outputs_set_follow_system: (args) => setFollowSystemOutput(Boolean(args.enabled)),
  outputs_set_fallback: (args) => setFallback(args.policy as FallbackPolicy),
  outputs_set_priority: (args) => setPriority(args.priority as PriorityOutput[]),
  outputs_set_return_when_reappears: (args) => setReturnWhenReappears(Boolean(args.enabled)),
  outputs_set_bit_perfect_when_off: (args) => setBitPerfectWhenOff(Boolean(args.enabled)),
  outputs_change_sample_rate: (args) => changeSampleRate(String(args.deviceId), Number(args.rate)),
  outputs_device_format: (args) => getOutputFormat(String(args.deviceId)),
  outputs_set_buffer_frames: (args) => setBufferFrames(String(args.deviceId), Number(args.frames)),
  outputs_set_bit_depth: (args) => setBitDepth(String(args.deviceId), Number(args.bits)),
  outputs_set_active_route: (args) => setActiveRoute(String(args.id)),
  outputs_save_route: (args) => saveRoute(args.draft as RouteDraft),
  outputs_delete_route: (args) => deleteRoute(String(args.id)),
  outputs_set_ab_pair: (args) => setAbPair(args.ids as string[]),
  outputs_switch_ab: () => switchAb(),
  outputs_set_group_destination_muted: (args) =>
    setGroupDestinationMuted(String(args.groupId), String(args.routeId), Boolean(args.muted)),
  outputs_set_group_destination_trim: (args) =>
    setGroupDestinationTrim(String(args.groupId), String(args.routeId), Number(args.trimDb)),
  outputs_set_group_playing: (args) => setGroupPlaying(String(args.groupId), Boolean(args.playing)),
  outputs_create_group: (args) => createGroup(String(args.name), args.routeIds as string[]),
  outputs_delete_group: (args) => deleteGroup(String(args.id)),
  outputs_set_device_volume: (args) => setDeviceVolume(String(args.deviceId), Number(args.percent)),
  outputs_set_device_mute: (args) => setDeviceMute(String(args.deviceId), Boolean(args.muted)),
  software_volume_get: () => getSoftwareVolume(),
  software_volume_set: (args) => setSoftwareVolume(Number(args.level)),
  devices_watch_start: () => undefined,
}

export { resetOutputsMock, stepActiveVolume, toggleActiveMute } from './outputsState'
