import { mockState } from './mockState'
import { MOCK_REMOTE_PIN } from './mockFixtures'
import { liveDeviceIds } from './mockRemote'

const MOCK_DEVICES = [
  {
    uid: 'mock-desk-speakers',
    name: 'Desk speakers',
    kind: 'output',
    transport: 'usb',
    inputChannels: 0,
    outputChannels: 2,
    nominalSampleRate: 48000,
    availableSampleRates: [44100, 48000, 96000],
    isDefault: true,
    alive: true,
  },
  {
    uid: 'mock-headphones',
    name: 'Headphones',
    kind: 'output',
    transport: 'bluetooth',
    inputChannels: 0,
    outputChannels: 2,
    nominalSampleRate: 48000,
    availableSampleRates: [48000],
    isDefault: false,
    alive: true,
  },
  {
    uid: 'mock-umik-1',
    name: 'UMIK-1',
    kind: 'input',
    transport: 'usb',
    inputChannels: 1,
    outputChannels: 0,
    nominalSampleRate: 48000,
    availableSampleRates: [44100, 48000, 96000],
    isDefault: true,
    alive: true,
  },
]

const MOCK_CHECK_LEVEL_MIN = -60
const MOCK_CHECK_LEVEL_MAX = -12

function phonesNow(count: number): string {
  if (count === 0) return 'No paired phone is connected right now.'
  return count === 1
    ? '1 phone is connected right now.'
    : `${count} phones are connected right now.`
}

function mockRejectLevel(level: unknown): void {
  if (typeof level !== 'number' || level < MOCK_CHECK_LEVEL_MIN || level > MOCK_CHECK_LEVEL_MAX) {
    throw {
      code: 'diagnostics.level',
      message: `The check level must be between ${MOCK_CHECK_LEVEL_MIN} and ${MOCK_CHECK_LEVEL_MAX} dBFS.`,
    }
  }
}

export function mockDiagnostics<T>(command: string, args?: Record<string, unknown>): T {
  switch (command) {
    case 'diagnostics_devices': {
      const writeTest = args?.writeTest !== false
      const before = Math.round(mockState.diagnosticsVolume * 1000) / 10
      const probe = writeTest
        ? {
            status: 'pass',
            detail: 'Stepped the volume by one point and restored it.',
            originalPercent: before,
            probePercent: before + 1,
            restoredPercent: before,
          }
        : null
      return {
        status: 'pass',
        summary: `${MOCK_DEVICES.filter((d) => d.kind === 'output').length} output and ${MOCK_DEVICES.filter((d) => d.kind === 'input').length} input devices.${probe ? ' ' + probe.detail : ''}`,
        devices: MOCK_DEVICES.map((device) => ({
          ...device,
          volume:
            device.kind === 'output'
              ? { levelPercent: before, writable: true, path: 'hardware' }
              : null,
        })),
        volumeTest: probe,
      } as T
    }
    case 'diagnostics_play_sweep': {
      const request = (args?.request ?? {}) as { levelDbfs?: number; channels?: number[] }
      mockRejectLevel(request.levelDbfs)
      return {
        completed: true,
        stopped: false,
        channels: request.channels ?? [0],
        levelDbfs: request.levelDbfs ?? -30,
        durationMs: 2250,
      } as T
    }
    case 'diagnostics_stop_audio':
      return false as T
    case 'diagnostics_loopback': {
      const request = (args?.request ?? {}) as { levelDbfs?: number }
      mockRejectLevel(request.levelDbfs)
      const left = {
        directDelayMs: 3.2,
        loopbackDelayMs: null,
        snrDb: 44,
        peakDbfs: -18.4,
        clipped: false,
        tooQuiet: false,
      }
      const right = { ...left, directDelayMs: 3.6 }
      return {
        status: 'pass',
        summary: 'Latency 3.4 ms, peak -18.4 dBFS.',
        stopped: false,
        left,
        right,
        latencyMs: 3.4,
        arrivalDifferenceMs: null,
        warnings: [],
      } as T
    }
    case 'diagnostics_correction':
      return {
        status: 'pass',
        summary:
          'Correction enabled with 1 stage. Right channel aligned by 1.0 ms. Bypass crossfade settled in 10.0 ms.',
        enabled: true,
        stageCount: 1,
        bypassEngaged: true,
        bypassReleased: true,
        channelDelayMs: [0, 1],
        crossfadeCompleted: true,
        crossfadeSettleMs: 10,
        crossfadeMaxError: 0,
      } as T
    case 'diagnostics_app_exclusion': {
      const identifier = typeof args?.identifier === 'string' ? args.identifier : null
      const candidates = [
        { identifier: 'com.apple.Music', name: 'Music' },
        { identifier: 'org.videolan.vlc', name: 'VLC' },
      ]
      if (!identifier) {
        return {
          status: 'skipped',
          summary: 'Choose an app to check.',
          supported: true,
          identifier: null,
          running: false,
          processObjects: 0,
          liveTapRunning: false,
          excludedInLiveTap: false,
          candidates,
        } as T
      }
      return {
        status: 'skipped',
        summary: `${identifier} is not playing audio right now. Start audio in the app and check again.`,
        supported: true,
        identifier,
        running: false,
        processObjects: 0,
        liveTapRunning: false,
        excludedInLiveTap: false,
        candidates,
      } as T
    }
    case 'diagnostics_survey_roundtrip':
      return {
        status: 'pass',
        summary: 'A synthetic recording saved, reloaded with a matching SHA-256, and was deleted.',
        samples: 4096,
        restored: 1,
        restoreFailures: 0,
        sha256: 'mock-sha256',
        sha256Matches: true,
        deleted: true,
      } as T
    case 'diagnostics_phone_link':
      return (
        mockState.remoteOn
          ? {
              status: 'pass',
              summary: `Remote is listening on port 8443 with a pinned certificate. ${phonesNow(liveDeviceIds().length)}`,
              enabled: true,
              running: true,
              port: 8443,
              mdns: true,
              certificatePin: MOCK_REMOTE_PIN,
              pairedDevices: mockState.remoteDevices.length,
              connectedPhones: liveDeviceIds().length,
            }
          : {
              status: 'skipped',
              summary: 'Remote is off. Turn it on under Remote devices, then run this check again.',
              enabled: false,
              running: false,
              port: null,
              mdns: false,
              certificatePin: null,
              pairedDevices: mockState.remoteDevices.length,
              connectedPhones: 0,
            }
      ) as T
    case 'diagnostics_report_path':
      return { path: '~/Documents/Neutrafi-report-20261120-100000.zip' } as T
    case 'diagnostics_dropouts':
      return {
        available: true,
        launchedAt: '2026-11-20T10:00:00Z',
        counts: { overloads: 0, underruns: 0, panics: 0 },
      } as T
    case 'diagnostics_export_report': {
      const path = String(args?.path ?? '')
      if (!path) throw { code: 'report.path', message: 'Enter a report path.' }
      return {
        path: path.endsWith('.zip') ? path : `${path}.zip`,
        overall: 'incomplete',
        leftOut: [],
      } as T
    }
    case 'diagnostics_report_link':
      // The browser preview has no logs or devices to put in the form.
      return 'https://github.com/neutrafi/neutrafi/issues/new?template=bug_report.yml&component=Desktop%20app' as T
    case 'diagnostics_pending_crash':
      return null as T
    default:
      throw { code: 'error', message: `unknown command: ${command}` }
  }
}
