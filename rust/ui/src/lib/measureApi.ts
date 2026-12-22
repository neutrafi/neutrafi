import { ApiError, call, subscribe } from './api'
import { resolvePlatform } from './platform'
import { isTauri } from './shell'
// eslint-disable-next-line no-restricted-imports -- browser preview measurement client
import { BrowserMeasurementClient } from './mock/measure'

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
  /** The device's name, when the system reports it. */
  name?: string
}

interface BandLevel {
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
  /** The microphone suppresses or levels the sound itself; absent for a phone. */
  processed?: boolean
  /** Raw meter levels; absent only from older payloads. */
  bands?: LevelBands
}

interface MeasureProgress {
  jobId: string
  /** `preparing`, `recording`, `deconvolving`, `analyzing` or `done`. */
  stage: string
  fraction: number
  recordedFrames: number
  totalFrames: number
  message: string
}

interface MeasureLevel {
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

interface MeasureErrorPayload {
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

/** The desktop client: commands over the transport, progress as backend events. */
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
    let unlisten: (() => void) | null = null
    try {
      unlisten = await subscribe<MeasureLevel>('measure://level', (payload) => {
        if (payload.jobId === 'level-check') handlers?.onLevel?.(payload)
      })
      return await this.invoke<MeasureLevelCheck>('measure_level_check', { request })
    } finally {
      unlisten?.()
    }
  }

  async capture(request: MeasureStartRequest, handlers?: MeasureHandlers): Promise<MeasureDone> {
    const unlisteners: Array<() => void> = []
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
      await subscribe<MeasureProgress>('measure://progress', (payload) => {
        handlers?.onProgress?.(payload)
      }),
      await subscribe<MeasureLevel>('measure://level', (payload) => {
        handlers?.onLevel?.(payload)
      }),
      await subscribe<MeasureDone>('measure://done', (payload) => {
        if (settled) return
        cleanup()
        resolveDone(payload)
      }),
      await subscribe<MeasureErrorPayload>('measure://error', (payload) => {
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
      return await call<T>(command, args)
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

/** Why a microphone calibration file was refused, with the line when one is to blame. */
export function micFileErrorCopy(error: unknown): string {
  const { line, message } = normalizeMeasureError(error)
  return `That file could not be used as a microphone calibration: ${line ? `line ${line}: ` : ''}${message}`
}

/** Why room measurement is unavailable on this system. */
export const ROOM_MEASUREMENT_UNAVAILABLE = 'Room measurement is not available on this system.'

/** The raw backend text behind a device error, shown under a Details disclosure. */
export function measureErrorDetail(error: unknown): string | null {
  const { code, message } = normalizeMeasureError(error)
  return code === 'measure.core_audio' || code === 'measure.backend' ? message : null
}

/** Human copy for every measurement failure the wizard can hit. */
export function measureErrorCopy(error: unknown): string {
  const apiError = normalizeMeasureError(error)
  switch (apiError.code) {
    case 'measure.permission':
      return resolvePlatform() === 'win'
        ? 'Microphone access is blocked. Open Settings › Privacy & security › Microphone, allow microphone access, then try again.'
        : 'Microphone access is not granted. Open System Settings › Privacy & Security › Microphone, enable Neutrafi, then try again.'
    case 'measure.cancelled':
      return 'Measurement cancelled. The device was released and playback restored; nothing was saved for this spot.'
    case 'measure.busy':
      return 'Another measurement is already running. Wait for it to finish or cancel it first.'
    case 'measure.no_signal':
      return 'No sweep reached the microphone. Check the input device, gain and that the speakers are on.'
    case 'measure.invalid_config':
      return `The measurement setup is incomplete: ${apiError.message}`
    case 'measure.core_audio':
    case 'measure.backend':
      return 'The audio device could not be used. Check that it is connected and not in use by another app, then try again.'
    case 'measure.unsupported':
      return ROOM_MEASUREMENT_UNAVAILABLE
    case 'measure.overflow':
    case 'measure.capture_short':
      return 'The capture dropped frames. Close other audio apps and measure this spot again.'
    default:
      return apiError.message
  }
}

/** One client for the survey. The browser mock is stateful (cancel). */
export const measurementClient: MeasurementClient = isTauri
  ? new TauriMeasurementClient()
  : new BrowserMeasurementClient()

/** The survey or check is over: the devices get back the sample rates a sweep changed. */
export const releaseMeasureDevices = (): Promise<unknown> =>
  call('measure_release_devices').catch(() => undefined)

export function isLiveMeasurementAvailable(): boolean {
  return isTauri
}
