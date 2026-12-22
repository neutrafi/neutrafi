import type {
  SurveyChannel,
  SurveyRoomCaptureRef,
  SurveyRoomChannelAnalysis,
  SurveyRoomChannelSummary,
} from '../survey'
import { mockRoomCurve, mockSpotCurves } from './curves'
import type { RoomAnalysis, RoomAnalyzeInput, RoomConvergence, RoomPoint } from '../roomApi'

export function nextId(prefix: string): string {
  sequence += 1
  return `${prefix}-browser-${Date.now().toString(36)}-${sequence}`
}

let sequence = 0

function presetRt60(preset: string): number {
  if (preset.includes('large')) return 0.8
  if (preset.includes('bright')) return 0.55
  if (preset.includes('small')) return 0.25
  return 0.4
}

export const browserAnalyses = new Map<string, RoomAnalysis>()

export function browserAnalysis(
  kind: 'wav' | 'rew' | 'simulated' | 'measured',
  source: string,
  magnitude: RoomPoint[],
  sampleRate: number,
  options: {
    irAvailable?: boolean
    rt60S?: number
    directDelayMs?: number
    surveyId?: string
    captures?: SurveyRoomCaptureRef[]
    channels?: SurveyRoomChannelAnalysis | null
    convergence?: RoomConvergence | null
  } = {},
): RoomAnalysis {
  const rt60S = options.rt60S ?? 0.31
  const directDelayMs = options.directDelayMs ?? 3.2
  const irAvailable = options.irAvailable ?? true
  const centers = [63, 125, 250, 500, 1000, 2000, 4000]
  const analysis: RoomAnalysis = {
    analysisId: nextId('analysis'),
    surveyId: options.surveyId,
    captures: options.captures ?? [],
    channels: options.channels ?? null,
    convergence: options.convergence,
    kind,
    source,
    sampleRate,
    directDelaySamples: irAvailable
      ? Number(((directDelayMs / 1000) * sampleRate).toFixed(3))
      : null,
    directDelayMs: irAvailable ? directDelayMs : null,
    direct: irAvailable
      ? {
          peakIndex: Math.round((directDelayMs / 1000) * sampleRate),
          delaySamples: (directDelayMs / 1000) * sampleRate,
          onsetIndex: Math.round((directDelayMs / 1000) * sampleRate),
          peakDb: -12,
        }
      : null,
    snrDb: irAvailable ? 42 : null,
    rt60: irAvailable ? { t20S: Number((rt60S * 1.02).toFixed(3)), t30S: rt60S, rt60S } : null,
    rt60Bands: irAvailable
      ? centers.map((centerHz, index) => {
          const value = rt60S * (0.82 + index * 0.05)
          return {
            centerHz,
            t20S: Number((value * 1.02).toFixed(3)),
            t30S: Number(value.toFixed(3)),
            rt60S: Number(value.toFixed(3)),
          }
        })
      : [],
    magnitude,
    modes: [
      { hz: 58, gainDb: 4.2, q: 5.2 },
      { hz: 92, gainDb: 3.1, q: 4.6 },
      { hz: 141, gainDb: 2.4, q: 6.8 },
    ],
    irAvailable,
    notes:
      kind === 'rew'
        ? [
            'Browser mock: REW text carries magnitude only; direct delay, RT60 and SNR are unavailable.',
          ]
        : kind === 'simulated'
          ? ['Browser mock of the synthetic shoebox simulation.']
          : kind === 'measured'
            ? ['Browser mock of the live capture average; the desktop app analyses the real IRs.']
            : ['Browser mock analysis; the desktop app uses nf-room for real files.'],
  }
  browserAnalyses.set(analysis.analysisId, analysis)
  return analysis
}

async function browserWavInfo(
  file: File,
): Promise<{ channels: number; sampleRate: number } | null> {
  if (!/\.wav$/i.test(file.name)) return null
  try {
    const view = new DataView(await file.arrayBuffer())
    if (view.byteLength < 44) return null
    const tag = (offset: number) => String.fromCharCode(...new Uint8Array(view.buffer, offset, 4))
    if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') return null
    let cursor = 12
    while (cursor + 24 <= view.byteLength) {
      const id = tag(cursor)
      const size = view.getUint32(cursor + 4, true)
      if (id === 'fmt ') {
        return {
          channels: view.getUint16(cursor + 10, true),
          sampleRate: view.getUint32(cursor + 12, true),
        }
      }
      cursor += 8 + size + (size % 2)
    }
  } catch {
    return null
  }
  return null
}

export async function mockImportIr(file: File): Promise<RoomAnalysis> {
  const kind = /\.wav$/i.test(file.name) ? 'wav' : 'rew'
  // Browser mode never executes Rust; the import page's TS parser has already
  // validated the file and rendered its header summary, so this returns a
  // deterministic mock analysis for the same file name.
  const info = await browserWavInfo(file)
  const magnitude = mockRoomCurve('average')
  const channels =
    info?.channels === 2
      ? {
          left: {
            channel: 'left',
            magnitude: mockRoomCurve('measured-left'),
            levelDb: null,
            directDelayMs: null,
            snrDb: 42,
            rt60S: 0.31,
            points: 1,
          },
          right: {
            channel: 'right',
            magnitude: mockRoomCurve('measured-right'),
            levelDb: null,
            directDelayMs: null,
            snrDb: 42,
            rt60S: 0.31,
            points: 1,
          },
          levelMatchDb: null,
          delayMatchMs: null,
          positions: 1,
        }
      : null
  const analysis = browserAnalysis(kind, file.name, magnitude, info?.sampleRate ?? 48_000, {
    irAvailable: kind === 'wav',
    rt60S: kind === 'wav' ? 0.31 : undefined,
    channels,
  })
  return analysis
}

export function mockSimulate(preset: string): RoomAnalysis {
  const magnitude = mockRoomCurve('average')
  return browserAnalysis('simulated', `Simulated: ${preset}`, magnitude, 48000, {
    rt60S: presetRt60(preset),
    directDelayMs: 3.2,
  })
}

function mockHandleParts(handle: string): { pointId: string; channel: SurveyChannel } {
  const parts = handle.split('/')
  const channel = parts[parts.length - 1]
  return {
    pointId: parts.length >= 2 ? parts[parts.length - 2] : handle,
    channel: channel === 'left' || channel === 'right' || channel === 'both' ? channel : 'both',
  }
}

function mockChannelSummary(
  channel: 'left' | 'right',
  handles: string[],
  verify = false,
): SurveyRoomChannelSummary {
  const curve = mockRoomCurve(
    verify ? 'after' : channel === 'left' ? 'measured-left' : 'measured-right',
  )
  const pointIds = [...new Set(handles.map((handle) => mockHandleParts(handle).pointId))]
  return {
    channel,
    magnitude: curve,
    levelDb: channel === 'left' ? -18.4 : -24.2,
    directDelayMs: channel === 'left' ? 3.2 : 3.4,
    snrDb: 44,
    rt60S: 0.32,
    points: Math.max(1, pointIds.length),
    spots: mockSpotCurves(pointIds),
  }
}

export async function mockAnalyzeCaptures(
  input: Omit<RoomAnalyzeInput, 'micText'>,
): Promise<RoomAnalysis> {
  const parsed = input.handles.map(mockHandleParts)
  const verifying = input.purpose === 'verify'
  const leftHandles = input.handles.filter((handle) => {
    const { channel } = mockHandleParts(handle)
    return channel === 'left' || channel === 'both'
  })
  const rightHandles = input.handles.filter((handle) => {
    const { channel } = mockHandleParts(handle)
    return channel === 'right' || channel === 'both'
  })
  const bothOnly = parsed.every(({ channel }) => channel === 'both')
  const leftBase =
    leftHandles.length > 0 ? mockChannelSummary('left', leftHandles, verifying) : null
  const left = bothOnly && leftBase ? { ...leftBase, channel: 'summed' } : leftBase
  const right =
    bothOnly && left
      ? { ...left }
      : rightHandles.length > 0
        ? mockChannelSummary('right', rightHandles, verifying)
        : null
  const magnitude =
    left && right
      ? left.magnitude.map((point, index) => ({
          hz: point.hz,
          db: (point.db + right.magnitude[index].db) / 2,
        }))
      : (left?.magnitude ?? right?.magnitude ?? mockRoomCurve(verifying ? 'after' : 'average'))
  const channels: SurveyRoomChannelAnalysis = {
    left,
    right,
    levelMatchDb: !bothOnly && left && right ? (left.levelDb ?? 0) - (right.levelDb ?? 0) : null,
    delayMatchMs:
      !bothOnly && left && right ? (left.directDelayMs ?? 0) - (right.directDelayMs ?? 0) : null,
    positions: Math.max(1, new Set(parsed.map((part) => part.pointId)).size),
  }
  const captures: SurveyRoomCaptureRef[] = parsed.map(({ pointId, channel }) => ({
    handle: `${input.surveyId}/${pointId}/${channel}`,
    pointId,
    label: `Point ${pointId.replace(/^p/, '')}`,
    channel,
    sampleRate: 48_000,
    directDelayMs: channel === 'right' ? 3.4 : 3.2,
    snrDb: 44,
    rt60S: 0.32,
    levelDb: channel === 'right' ? -24.2 : -18.4,
    clipped: false,
    driftPpm: 2.4,
    driftWarning: null,
  }))
  // The desktop computes convergence from the real capture curves; the mock
  // mirrors its shape from the spot count (MIN_SPOTS 5, settle 0.3 dB,
  // MAX_SPOTS 15 in `nf-room`). Each speaker is captured separately at a spot.
  const spots = new Set(input.handles.map((handle) => mockHandleParts(handle).pointId)).size
  const changeDb = spots < 2 ? null : 1.5 / spots
  const convergence: RoomConvergence = {
    spots,
    changeDb,
    settled: spots >= 5 && changeDb !== null && changeDb < 0.3,
    atCap: spots >= 15,
  }
  const analysis = browserAnalysis(
    'measured',
    `Measured: ${channels.positions} position${channels.positions === 1 ? '' : 's'}`,
    magnitude,
    48_000,
    {
      rt60S: verifying ? 0.31 : 0.32,
      surveyId: input.surveyId,
      captures,
      channels,
      convergence,
    },
  )
  return analysis
}
