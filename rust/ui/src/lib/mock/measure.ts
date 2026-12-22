import { ApiError } from '../api'
import type {
  LevelBands,
  MeasureCapture,
  MeasureDone,
  MeasureHandlers,
  MeasureInputDevice,
  MeasureLevelCheck,
  MeasureLevelCheckRequest,
  MeasureOutput,
  MeasurePermission,
  MeasureStartRequest,
  MeasureWarning,
  MeasurementClient,
} from '../measureApi'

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

const MOCK_OUTPUT: MeasureOutput = { uid: 'mock-system-output', outputChannels: 2 }

export type MockLevelScenario = 'too-quiet' | 'good' | 'clipping' | 'noisy' | 'processed'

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
          : mockLevelScenario === 'processed'
            ? {
                rmsDbfs: -24.6,
                peakDbfs: -14.2,
                noiseFloorDbfs: -120,
                snrDb: 95.4,
                clipped: false,
                processed: true,
              }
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
    directDelayMs: request.loopbackChannel ? (target.channel === 'right' ? 3.4 : 3.2) : null,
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

export class BrowserMeasurementClient implements MeasurementClient {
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
    this.cancelled = false
    const result = mockLevelResult()
    for (let step = 1; step <= 12; step += 1) {
      await wait(55)
      this.stopIfCancelled()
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
      this.stopIfCancelled()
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

  private stopIfCancelled() {
    if (!this.cancelled) return
    throw new ApiError({
      code: 'measure.cancelled',
      message: 'Measurement cancelled. The device was released and playback restored.',
    })
  }

  async cancel(): Promise<void> {
    this.cancelled = true
  }
}

function measureNeedsDesktop(): never {
  throw new ApiError({
    code: 'measure.desktop',
    message: 'Measuring the room needs the desktop app.',
  })
}

/**
 * The raw measurement commands. The browser client above simulates the flow for the
 * wizard; a real level check or sweep needs the desktop's audio device.
 */
export const measureCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  measure_list_inputs: () => MOCK_INPUT_DEVICES.map((device) => ({ ...device })),
  measure_default_output: () => ({ ...MOCK_OUTPUT }),
  measure_permission_status: (): MeasurePermission => ({ status: 'authorized', authorized: true }),
  measure_level_check: () => measureNeedsDesktop(),
  measure_start: () => measureNeedsDesktop(),
  // Nothing runs in the browser, so there is never a job to cancel.
  measure_cancel: () => ({ cancelled: false }),
  measure_release_devices: () => null,
}
