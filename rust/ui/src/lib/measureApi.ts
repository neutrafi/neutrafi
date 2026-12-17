/**
 * Live macOS measurement bridge for the speaker & room survey.
 *
 * In the Tauri shell these functions drive the `measure_*` commands (Core Audio
 * sweep + record via `nf-audio-macos`) and subscribe to the `measure://*`
 * events. In a plain browser (`npm run dev`, Vitest, Playwright) the mock
 * client below produces the same payloads on a timer, so the wizard, the room
 * map and every guidance message stay testable without a microphone.
 *
 * Raw captured audio never crosses this module: the session hands back an
 * extracted impulse response per take, which is the only thing forwarded to
 * `room_analyze_captures`.
 */
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { ApiError, isTauri } from './api'

export interface MeasureInputDevice {
  uid: string
  name: string
  inputChannels: number
  outputChannels: number
  transport: string
  nominalSampleRate: number
  availableSampleRates: number[]
  isDefault: boolean
}

export interface MeasurePermission {
  /** `notDetermined`, `denied`, `restricted`, `authorized` or `unknown`. */
  status: string
  authorized: boolean
}

export interface MeasureOutput {
  uid: string
  outputChannels: number
}

export interface BandLevel {
  rmsDbfs: number
  peakDbfs: number
  noiseFloorDbfs: number | null
}

export interface LevelBands {
  full: BandLevel
  low: BandLevel
  mid: BandLevel
  high: BandLevel
}

export interface MeasureLevelCheck {
  rmsDbfs: number
  peakDbfs: number
  noiseFloorDbfs: number | null
  snrDb: number | null
  clipped: boolean
  /** Raw meter levels; absent only from older payloads. */
  bands?: LevelBands
}

export interface MeasureProgress {
  jobId: string
  /** `preparing`, `recording`, `deconvolving`, `analyzing` or `done`. */
  stage: string
  fraction: number
  recordedFrames: number
  totalFrames: number
  message: string
}

export interface MeasureLevel {
  jobId: string
  rmsDbfs: number
  peakDbfs: number
  clipped: boolean
}

/** Per-band signal-to-noise ratio of one take, in dB. */
export interface MeasureBandSnr {
  lowDb: number
  midDb: number
  highDb: number
  /** Every band meets 20 / 15 / 10 dB. */
  passes: boolean
  /** The 30–300 Hz band falls short. */
  bassFails: boolean
}

export interface MeasureTake {
  index: number
  directDelaySamples: number
  irOffsetSamples: number
  peakIndex: number
  onsetIndex: number
  delaySamples: number
  peakAmplitude: number
  peakDb: number
  rt60S: number | null
  t20S: number | null
  t30S: number | null
  snrDb: number | null
  /** Absent from mocks and older builds. */
  bandSnr?: MeasureBandSnr | null
  loopbackDelaySamples: number | null
  magnitude: Array<{ hz: number; db: number }>
}

export interface MeasureWarning {
  code: string
  message: string
}

/** Opaque desktop capture handle plus the small metrics the wizard renders. */
export interface MeasureCapture {
  handle: string
  surveyId: string
  pointId: string
  /** `left`, `right` or `both`. */
  channel: string
  label: string
  sampleRate: number
  samples: number
  peakDb: number
  levelDb: number
  snrDb: number | null
  rt60S: number | null
  directDelayMs: number | null
  clipped: boolean
  driftPpm: number | null
  driftWarning: string | null
  preview: Array<{ hz: number; db: number }>
}

export interface MeasureDone {
  jobId: string
  sampleRate: number
  takes: MeasureTake[]
  /** Present when the request named a survey position/channel. */
  capture: MeasureCapture | null
  driftPpm: number | null
  driftSamples: number | null
  driftSpanSeconds: number | null
  noiseFloorDbfs: number | null
  peakDbfs: number
  clipped: boolean
  tooQuiet: boolean
  warnings: MeasureWarning[]
  /** Per-band SNR of a phone capture, which has no takes. */
  bandSnr?: MeasureBandSnr | null
}

export interface MeasureErrorPayload {
  jobId: string
  code: string
  message: string
}

export interface MeasureStartRequest {
  outputUid: string
  outputChannel?: number
  outputRoute?: number[]
  inputUid: string
  inputChannel?: number
  loopbackChannel?: number | null
  sampleRate?: number
  startHz?: number
  endHz?: number
  durationS?: number
  levelDbfs?: number
  repeats?: number
  /** Keeps the live correction running so a verification sweep measures it. */
  keepLiveProcessing?: boolean
  /**
   * Store the extracted IR desktop-side and return only a handle + metrics.
   * Survey measurements always set this; the IR never crosses IPC.
   */
  capture?: {
    surveyId: string
    pointId: string
    label?: string
    channel: 'left' | 'right' | 'both'
  }
}

export interface MeasureLevelCheckRequest {
  outputUid: string
  outputChannel?: number
  inputUid: string
  inputChannel?: number
  sampleRate?: number
  levelDbfs?: number
  burstS?: number
}

export interface MeasureHandlers {
  onProgress?: (progress: MeasureProgress) => void
  onLevel?: (level: MeasureLevel) => void
}

export interface MeasurementClient {
  listInputs(): Promise<MeasureInputDevice[]>
  defaultOutput(): Promise<MeasureOutput>
  permission(): Promise<MeasurePermission>
  requestPermission(): Promise<MeasurePermission>
  levelCheck(
    request: MeasureLevelCheckRequest,
    handlers?: Pick<MeasureHandlers, 'onLevel'>,
  ): Promise<MeasureLevelCheck>
  capture(request: MeasureStartRequest, handlers?: MeasureHandlers): Promise<MeasureDone>
  cancel(): Promise<void>
}

/** Deterministic inputs used by the browser preview and Vitest. */
export const MOCK_INPUT_DEVICES: ReadonlyArray<MeasureInputDevice> = [
  {
    uid: 'mock-umik-1',
    name: 'UMIK-1',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'usb',
    nominalSampleRate: 48_000,
    availableSampleRates: [44_100, 48_000, 96_000],
    isDefault: true,
  },
  {
    uid: 'mock-volt-2',
    name: 'Volt 2',
    inputChannels: 2,
    outputChannels: 2,
    transport: 'usb',
    nominalSampleRate: 48_000,
    availableSampleRates: [44_100, 48_000, 96_000],
    isDefault: false,
  },
  {
    uid: 'mock-built-in',
    name: 'Built-in microphone',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'builtIn',
    nominalSampleRate: 48_000,
    availableSampleRates: [48_000],
    isDefault: false,
  },
]

export const MOCK_OUTPUT: MeasureOutput = { uid: 'mock-system-output', outputChannels: 2 }

export type MockLevelScenario = 'too-quiet' | 'good' | 'clipping' | 'noisy'

let mockLevelScenario: MockLevelScenario = 'good'

/** Only affects the browser mock; the desktop path reads the real device. */
export function setMockLevelScenario(scenario: MockLevelScenario): void {
  mockLevelScenario = scenario
}

function mockBands(rmsDbfs: number, peakDbfs: number, noiseFloorDbfs: number): LevelBands {
  return {
    full: { rmsDbfs, peakDbfs, noiseFloorDbfs },
    low: { rmsDbfs: rmsDbfs - 1.6, peakDbfs: peakDbfs - 2.1, noiseFloorDbfs: noiseFloorDbfs + 6 },
    mid: { rmsDbfs: rmsDbfs - 2.7, peakDbfs: peakDbfs - 3.3, noiseFloorDbfs: noiseFloorDbfs - 2 },
    high: { rmsDbfs: rmsDbfs - 5.4, peakDbfs: peakDbfs - 5.8, noiseFloorDbfs: noiseFloorDbfs - 6 },
  }
}

function mockLevelResult(): MeasureLevelCheck {
  const base =
    mockLevelScenario === 'too-quiet'
      ? { rmsDbfs: -51.4, peakDbfs: -38.0, noiseFloorDbfs: -68, snrDb: 16.6, clipped: false }
      : mockLevelScenario === 'clipping'
        ? { rmsDbfs: -0.4, peakDbfs: 0.4, noiseFloorDbfs: -62, snrDb: 61.6, clipped: true }
        : mockLevelScenario === 'noisy'
          ? { rmsDbfs: -21.4, peakDbfs: -11.0, noiseFloorDbfs: -38, snrDb: 16.6, clipped: false }
          : { rmsDbfs: -18.2, peakDbfs: -8.4, noiseFloorDbfs: -64, snrDb: 45.8, clipped: false }
  return { ...base, bands: mockBands(base.rmsDbfs, base.peakDbfs, base.noiseFloorDbfs) }
}

function mockMagnitude(): Array<{ hz: number; db: number }> {
  return Array.from({ length: 64 }, (_, index) => {
    const hz = Number((20 * 1000 ** (index / 63)).toFixed(2))
    const log = Math.log2(hz)
    return {
      hz,
      db: Number(
        (
          4.2 * Math.exp(-((log - Math.log2(70)) ** 2) / 2.4) -
          1.6 * Math.exp(-((log - Math.log2(420)) ** 2) / 1.8)
        ).toFixed(3),
      ),
    }
  })
}

function mockPreview(seed: number): Array<{ hz: number; db: number }> {
  return Array.from({ length: 256 }, (_, index) => {
    const hz = Number((20 * 1000 ** (index / 255)).toFixed(2))
    const log = Math.log2(hz)
    const tilt = Math.sin(log * 1.7 + seed) * 0.7
    return {
      hz,
      db: Number(
        (
          4.2 * Math.exp(-((log - Math.log2(70)) ** 2) / 2.4) -
          1.6 * Math.exp(-((log - Math.log2(420)) ** 2) / 1.8) +
          tilt
        ).toFixed(3),
      ),
    }
  })
}

function mockCapture(request: MeasureStartRequest): MeasureCapture | null {
  const target = request.capture
  if (!target) return null
  const seed = target.channel === 'right' ? 1.1 : target.channel === 'both' ? 0.4 : -0.7
  const levelDb = target.channel === 'right' ? -24.2 : target.channel === 'both' ? -21.0 : -18.4
  return {
    handle: `${target.surveyId}/${target.pointId}/${target.channel}`,
    surveyId: target.surveyId,
    pointId: target.pointId,
    channel: target.channel,
    label: target.label ?? `Point ${target.pointId}`,
    sampleRate: request.sampleRate ?? 48_000,
    samples: 21601,
    peakDb: levelDb + 10,
    levelDb,
    snrDb: 44,
    rt60S: 0.32,
    directDelayMs: target.channel === 'right' ? 3.4 : 3.2,
    clipped: false,
    driftPpm: request.loopbackChannel ? 2.4 : null,
    driftWarning: request.loopbackChannel
      ? null
      : 'No loopback reference: clock drift cannot be measured.',
    preview: mockPreview(seed),
  }
}

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

class BrowserMeasurementClient implements MeasurementClient {
  private cancelled = false

  async listInputs(): Promise<MeasureInputDevice[]> {
    await wait(10)
    return MOCK_INPUT_DEVICES.map((device) => ({ ...device }))
  }

  async defaultOutput(): Promise<MeasureOutput> {
    return { ...MOCK_OUTPUT }
  }

  async permission(): Promise<MeasurePermission> {
    return { status: 'authorized', authorized: true }
  }

  async requestPermission(): Promise<MeasurePermission> {
    await wait(80)
    return { status: 'authorized', authorized: true }
  }

  async levelCheck(
    _request: MeasureLevelCheckRequest,
    handlers?: Pick<MeasureHandlers, 'onLevel'>,
  ): Promise<MeasureLevelCheck> {
    const result = mockLevelResult()
    for (let step = 1; step <= 12; step += 1) {
      await wait(55)
      handlers?.onLevel?.({
        jobId: 'level-check',
        rmsDbfs: result.rmsDbfs - (12 - step) * 1.1,
        peakDbfs: result.peakDbfs - (12 - step) * 1.1,
        clipped: false,
      })
    }
    return result
  }

  async capture(request: MeasureStartRequest, handlers?: MeasureHandlers): Promise<MeasureDone> {
    this.cancelled = false
    const steps = 14
    for (let step = 1; step <= steps; step += 1) {
      await wait(55)
      if (this.cancelled) {
        throw new ApiError({
          code: 'measure.cancelled',
          message: 'Measurement cancelled. The device was released and playback restored.',
        })
      }
      handlers?.onProgress?.({
        jobId: 'mock-measure',
        stage: step < 9 ? 'recording' : step < 12 ? 'deconvolving' : 'analyzing',
        fraction: step / steps,
        recordedFrames: Math.round((step / steps) * 5 * 48_000),
        totalFrames: 5 * 48_000,
        message: step < 9 ? 'Recording sweep' : 'Analysing impulse response',
      })
      handlers?.onLevel?.({
        jobId: 'mock-measure',
        rmsDbfs: -18.2 + Math.sin(step) * 1.2,
        peakDbfs: -8.4,
        clipped: false,
      })
    }
    const sampleRate = request.sampleRate ?? 48_000
    const warnings: MeasureWarning[] = []
    if (!request.loopbackChannel) {
      warnings.push({
        code: 'measure.no_drift_reference',
        message: 'Input and output use different clocks and no loopback reference was configured.',
      })
    }
    return {
      jobId: 'mock-measure',
      sampleRate,
      capture: mockCapture(request),
      takes: [
        {
          index: 0,
          directDelaySamples: 153.6,
          irOffsetSamples: 480,
          peakIndex: 153,
          onsetIndex: 150,
          delaySamples: 153.6,
          peakAmplitude: 0.82,
          peakDb: -12.1,
          rt60S: 0.32,
          t20S: 0.33,
          t30S: 0.32,
          snrDb: 44,
          loopbackDelaySamples: request.loopbackChannel ? 140 : null,
          magnitude: mockMagnitude(),
        },
      ],
      driftPpm: request.loopbackChannel ? 2.4 : null,
      driftSamples: request.loopbackChannel ? 0.6 : null,
      driftSpanSeconds: request.loopbackChannel ? 5 : null,
      noiseFloorDbfs: -64,
      peakDbfs: -8.4,
      clipped: false,
      tooQuiet: false,
      warnings,
    }
  }

  async cancel(): Promise<void> {
    this.cancelled = true
  }
}

class TauriMeasurementClient implements MeasurementClient {
  async listInputs(): Promise<MeasureInputDevice[]> {
    return this.invoke<MeasureInputDevice[]>('measure_list_inputs')
  }

  async defaultOutput(): Promise<MeasureOutput> {
    return this.invoke<MeasureOutput>('measure_default_output')
  }

  async permission(): Promise<MeasurePermission> {
    return this.invoke<MeasurePermission>('measure_permission_status')
  }

  async requestPermission(): Promise<MeasurePermission> {
    return this.invoke<MeasurePermission>('measure_request_permission')
  }

  async levelCheck(
    request: MeasureLevelCheckRequest,
    handlers?: Pick<MeasureHandlers, 'onLevel'>,
  ): Promise<MeasureLevelCheck> {
    let unlisten: UnlistenFn | null = null
    try {
      unlisten = await listen<MeasureLevel>('measure://level', (event) => {
        if (event.payload.jobId === 'level-check') handlers?.onLevel?.(event.payload)
      })
      return await this.invoke<MeasureLevelCheck>('measure_level_check', { request })
    } finally {
      unlisten?.()
    }
  }

  async capture(request: MeasureStartRequest, handlers?: MeasureHandlers): Promise<MeasureDone> {
    const unlisteners: UnlistenFn[] = []
    let settled = false
    let resolveDone: (value: MeasureDone) => void = () => undefined
    let rejectDone: (reason: unknown) => void = () => undefined
    const done = new Promise<MeasureDone>((resolve, reject) => {
      resolveDone = resolve
      rejectDone = reject
    })
    const cleanup = () => {
      settled = true
      for (const unlisten of unlisteners) unlisten()
    }
    const fail = (error: unknown) => {
      if (settled) return
      cleanup()
      rejectDone(error)
    }
    unlisteners.push(
      await listen<MeasureProgress>('measure://progress', (event) => {
        handlers?.onProgress?.(event.payload)
      }),
      await listen<MeasureLevel>('measure://level', (event) => {
        handlers?.onLevel?.(event.payload)
      }),
      await listen<MeasureDone>('measure://done', (event) => {
        if (settled) return
        cleanup()
        resolveDone(event.payload)
      }),
      await listen<MeasureErrorPayload>('measure://error', (event) => {
        const payload = event.payload
        fail(
          new ApiError({
            code: payload.code || 'measure.error',
            message: payload.message || 'The measurement failed.',
          }),
        )
      }),
    )
    try {
      await this.invoke<{ jobId: string }>('measure_start', { request })
      return await done
    } catch (error) {
      fail(error)
      return done
    }
  }

  async cancel(): Promise<void> {
    await this.invoke<{ cancelled: boolean }>('measure_cancel')
  }

  private async invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    try {
      return await invoke<T>(command, args)
    } catch (error) {
      throw normalizeMeasureError(error)
    }
  }
}

export function normalizeMeasureError(error: unknown): ApiError {
  if (error instanceof ApiError) return error
  if (typeof error === 'object' && error !== null) {
    const payload = error as { code?: unknown; message?: unknown }
    return new ApiError({
      code: typeof payload.code === 'string' && payload.code ? payload.code : 'measure.error',
      message:
        typeof payload.message === 'string' && payload.message ? payload.message : String(error),
    })
  }
  return new ApiError({ code: 'measure.error', message: String(error) })
}

/** Why room measurement is unavailable on this system. */
export const ROOM_MEASUREMENT_UNAVAILABLE =
  'Room measurement needs macOS 14.2 or newer in this build.'

/** Human copy for every measurement failure the wizard can hit. */
export function measureErrorCopy(error: unknown): string {
  const apiError = normalizeMeasureError(error)
  switch (apiError.code) {
    case 'measure.permission':
      return 'Microphone access is not granted. Open System Settings › Privacy & Security › Microphone, enable Neutrafi, then try again.'
    case 'measure.cancelled':
      return 'Measurement cancelled. The device was released and playback restored; nothing was saved for this position.'
    case 'measure.busy':
      return 'Another measurement is already running. Wait for it to finish or cancel it first.'
    case 'measure.no_signal':
      return 'No sweep reached the microphone. Check the input device, gain and that the speakers are on.'
    case 'measure.invalid_config':
      return `The measurement setup is incomplete: ${apiError.message}`
    case 'measure.core_audio':
    case 'measure.backend':
      return `The audio device could not be used: ${apiError.message}`
    case 'measure.unsupported':
      return ROOM_MEASUREMENT_UNAVAILABLE
    case 'measure.overflow':
    case 'measure.capture_short':
      return 'The capture dropped frames. Close other audio apps and retry this position.'
    default:
      return apiError.message
  }
}

export function createMeasurementClient(): MeasurementClient {
  return isTauri ? new TauriMeasurementClient() : new BrowserMeasurementClient()
}

/** One client for the survey; the browser mock is stateful (cancel). */
export const measurementClient: MeasurementClient = createMeasurementClient()

export function isLiveMeasurementAvailable(): boolean {
  return isTauri
}
