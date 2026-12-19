import type { CustomCurve, Profile } from '../../types'
import * as api from '../api'
import { ApiError } from '../api'
import { interpolateDb, isValidCustomCurve } from '../customCurve'
import { defaultSettings } from '../eq'
import { parseMicCalibration, micFileSha256 } from '../micFile'
import { targetResponseDb } from '../target'
import {
  channelDelayFor,
  mockRoomCurve,
  mockSpotCurves,
  type SurveyChannel,
  type SurveyRoomBand,
  type SurveyRoomCaps,
  type SurveyRoomCaptureRef,
  type SurveyRoomChannelAnalysis,
  type SurveyRoomChannelSummary,
  type SurveyRoomDesign,
} from '../survey'
import type {
  RoomAnalysis,
  RoomAnalyzeInput,
  RoomConvergence,
  RoomCurveInfo,
  RoomDesignRequest,
  RoomDesignResult,
  RoomMicSummary,
  RoomPoint,
  RoomSaveInput,
  RoomSaveResult,
  RoomTargetSpec,
} from '../roomApi'

function nextId(prefix: string): string {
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

const browserAnalyses = new Map<string, RoomAnalysis>()

function browserAnalysis(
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

async function mockImportIr(file: File): Promise<RoomAnalysis> {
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

function mockSimulate(preset: string): RoomAnalysis {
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

async function mockAnalyzeCaptures(input: RoomAnalyzeInput): Promise<RoomAnalysis> {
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

function targetAtValues(
  hz: number,
  values: { bassDb: number; tiltDbAt20k: number; trebleDb: number },
): number {
  return targetResponseDb(hz, {
    bassDb: values.bassDb,
    tiltDb: values.tiltDbAt20k,
    trebleDb: values.trebleDb,
    earGainDb: 0,
  })
}

function averageInBand(
  points: RoomPoint[],
  deltas: number[],
  centerHz: number,
  halfWidth: number,
): number {
  let sum = 0
  let count = 0
  points.forEach((point, index) => {
    if (Math.abs(Math.log2(point.hz / centerHz)) <= halfWidth) {
      sum += deltas[index]
      count += 1
    }
  })
  return count > 0 ? sum / count : 0
}

function deviationFor(
  points: RoomPoint[],
  response: number[],
  target: number[],
): SurveyRoomDesign['deviationBefore'] {
  const difference = response.map((value, index) => value - target[index])
  const rms = (low: number, high: number) => {
    let sum = 0
    let count = 0
    points.forEach((point, index) => {
      if (point.hz >= low && point.hz <= high) {
        sum += difference[index] ** 2
        count += 1
      }
    })
    return count > 0 ? Math.sqrt(sum / count) : 0
  }
  return {
    rms20To200Db: rms(20, 200),
    rms200To10kDb: rms(200, 10_000),
    rms100To300Db: rms(100, 300),
    maxAbsDb: difference.reduce((peak, value) => Math.max(peak, Math.abs(value)), 0),
  }
}

interface BrowserChannelDesign {
  channel: 'left' | 'right' | 'both'
  bands: SurveyRoomBand[]
  measured: RoomPoint[]
  target: RoomPoint[]
  corrected: RoomPoint[]
  correction: RoomPoint[]
  deviationBefore: SurveyRoomDesign['deviationBefore']
  deviationAfter: SurveyRoomDesign['deviationAfter']
  gainTrimDb: number
  preampDb: number
}

function browserChannelDesign(
  points: RoomPoint[],
  request: RoomDesignRequest,
  caps: SurveyRoomCaps,
  channel: 'left' | 'right' | 'both',
  gainTrimDb: number,
  fit = false,
): BrowserChannelDesign {
  const target = points.map((point) => ({
    hz: point.hz,
    db: fit ? point.db : targetAtValues(point.hz, request.target),
  }))
  const amount = caps.amount ?? 1
  const measured = points.map((point) => (fit ? 0 : point.db))
  const deltas = points.map((_, index) => amount * (target[index].db - measured[index]))
  const candidates = [
    40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600, 2000, 2500,
    3150, 4000, 5000, 6300, 8000,
  ]
    .filter((hz) => hz >= caps.minHz && hz <= caps.maxHz)
    .map((hz) => {
      const gain = Math.max(
        -caps.maxCutDb,
        Math.min(caps.maxBoostDb, averageInBand(points, deltas, hz, 1 / 3)),
      )
      return {
        hz,
        gainDb: gain,
        q: 1.4,
        kind: 'peaking',
        channel,
      } satisfies SurveyRoomBand
    })
    .filter((band) => Math.abs(band.gainDb) >= 0.4)
    .toSorted((left, right) => Math.abs(right.gainDb) - Math.abs(left.gainDb))
    .slice(0, caps.maxBands)
    .toSorted((left, right) => left.hz - right.hz)

  const correction = points.map((point) => {
    let value = gainTrimDb
    for (const band of candidates) {
      const octaves = Math.log2(point.hz / band.hz)
      const sigma = 0.5 / band.q
      value += band.gainDb * Math.exp(-(octaves * octaves) / (2 * sigma * sigma))
    }
    return Math.max(-caps.maxCutDb, Math.min(caps.maxBoostDb, value))
  })
  if (Math.abs(gainTrimDb) > 1e-9) {
    // A low shelf at 20 Hz is a broadband gain for the audio band.
    candidates.push({
      hz: 20,
      gainDb: gainTrimDb,
      q: 0.7,
      kind: 'lowShelf',
      channel,
    })
  }
  const corrected = measured.map((value, index) => value + correction[index])
  const targetValues = target.map((point) => point.db)
  return {
    channel,
    bands: candidates,
    measured: points.map((point, index) => ({ hz: point.hz, db: measured[index] })),
    target,
    corrected: points.map((point, index) => ({ hz: point.hz, db: corrected[index] })),
    correction: points.map((point, index) => ({ hz: point.hz, db: correction[index] })),
    deviationBefore: deviationFor(points, measured, targetValues),
    deviationAfter: deviationFor(points, corrected, targetValues),
    gainTrimDb,
    preampDb: -Math.max(0, ...candidates.map((band) => band.gainDb)),
  }
}

function maxFitError(target: RoomPoint[], corrected: RoomPoint[]): number {
  let worst = 0
  target.forEach((point, index) => {
    if (point.hz >= 20 && point.hz <= 10_000) {
      worst = Math.max(worst, Math.abs(point.db - (corrected[index]?.db ?? 0)))
    }
  })
  return worst
}

function browserDesign(request: RoomDesignRequest): RoomDesignResult {
  const stored = request.analysisId ? browserAnalyses.get(request.analysisId) : undefined
  const points = stored?.magnitude ?? request.magnitude ?? []
  if (points.length < 8) {
    throw new ApiError({
      code: 'room.design',
      message: `Need at least 8 magnitude points (got ${points.length}).`,
    })
  }
  const caps: SurveyRoomCaps = {
    maxBoostDb: 6,
    maxCutDb: 12,
    maxBands: 16,
    minHz: 20,
    maxHz: 10_000,
    nullDepthDb: 6,
    nullWidthOctaves: 1 / 6,
    maxQ: 18,
    ...request.caps,
  }
  const fit = request.fitMagnitude === true
  const channels = stored?.channels
  const bothOnly = stored?.captures?.length
    ? stored.captures.every((capture) => capture.channel === 'both')
    : false
  if (channels?.left && channels.right && !bothOnly) {
    const selection = request.channelSelection
    if (selection === 'left' || selection === 'right') {
      const source = selection === 'left' ? channels.left : channels.right
      const single = browserChannelDesign(source.magnitude, request, caps, selection, 0, fit)
      return {
        channelDelayMs: { left: 0, right: 0 },
        designId: nextId('design'),
        analysisId: stored?.analysisId ?? request.analysisId ?? '',
        sampleRate: stored?.sampleRate ?? 48_000,
        bands: single.bands,
        preampDb: single.preampDb,
        measured: single.measured,
        target: single.target,
        corrected: single.corrected,
        correction: single.correction,
        deviationBefore: single.deviationBefore,
        deviationAfter: single.deviationAfter,
        caps,
        targetParams: request.target,
        roomTarget: request.roomTarget ?? null,
        channels: null,
        fitMaxErrorDb: fit ? maxFitError(single.target, single.corrected) : null,
      }
    }
    const perChannelCaps: SurveyRoomCaps = {
      ...caps,
      maxBands: Math.max(1, Math.floor(caps.maxBands / 2) - (request.correctLevel ? 1 : 0)),
    }
    const levelMatch = channels.levelMatchDb ?? 0
    const trimLeft = request.correctLevel && levelMatch > 0 ? -levelMatch : 0
    const trimRight = request.correctLevel && levelMatch < 0 ? levelMatch : 0
    const left = browserChannelDesign(
      channels.left.magnitude,
      request,
      perChannelCaps,
      'left',
      trimLeft,
      fit,
    )
    const right = browserChannelDesign(
      channels.right.magnitude,
      request,
      perChannelCaps,
      'right',
      trimRight,
      fit,
    )
    const average = (key: 'measured' | 'corrected' | 'correction' | 'target') =>
      left[key].map((point, index) => ({
        hz: point.hz,
        db: (point.db + right[key][index].db) / 2,
      }))
    const measured = average('measured')
    const corrected = average('corrected')
    const correction = average('correction')
    const target = average('target')
    return {
      channelDelayMs: channelDelayFor(channels.delayMatchMs, request.alignArrival ?? null),
      designId: nextId('design'),
      analysisId: stored?.analysisId ?? request.analysisId ?? '',
      sampleRate: stored?.sampleRate ?? 48_000,
      bands: [...left.bands, ...right.bands],
      preampDb: Math.min(left.preampDb, right.preampDb),
      measured,
      target,
      corrected,
      correction,
      deviationBefore: deviationFor(
        measured,
        measured.map((point) => point.db),
        target.map((point) => point.db),
      ),
      deviationAfter: deviationFor(
        measured,
        corrected.map((point) => point.db),
        target.map((point) => point.db),
      ),
      caps,
      targetParams: request.target,
      roomTarget: request.roomTarget ?? null,
      channels: {
        left: {
          channel: 'left',
          bands: left.bands,
          measured: left.measured,
          target: left.target,
          corrected: left.corrected,
          correction: left.correction,
          deviationBefore: left.deviationBefore,
          deviationAfter: left.deviationAfter,
          gainTrimDb: left.gainTrimDb,
          levelDb: channels.left.levelDb,
          directDelayMs: channels.left.directDelayMs,
        },
        right: {
          channel: 'right',
          bands: right.bands,
          measured: right.measured,
          target: right.target,
          corrected: right.corrected,
          correction: right.correction,
          deviationBefore: right.deviationBefore,
          deviationAfter: right.deviationAfter,
          gainTrimDb: right.gainTrimDb,
          levelDb: channels.right.levelDb,
          directDelayMs: channels.right.directDelayMs,
        },
        levelMatchDb: channels.levelMatchDb,
        delayMatchMs: channels.delayMatchMs,
      },
      fitMaxErrorDb: fit
        ? Math.max(
            maxFitError(left.target, left.corrected),
            maxFitError(right.target, right.corrected),
          )
        : null,
    }
  }
  const singleChannel =
    request.channelSelection === 'left'
      ? 'left'
      : request.channelSelection === 'right'
        ? 'right'
        : 'both'
  const single = browserChannelDesign(points, request, caps, singleChannel, 0, fit)
  return {
    channelDelayMs: { left: 0, right: 0 },
    designId: nextId('design'),
    analysisId: stored?.analysisId ?? request.analysisId ?? '',
    sampleRate: stored?.sampleRate ?? 48_000,
    bands: single.bands,
    preampDb: single.preampDb,
    measured: single.measured,
    target: single.target,
    corrected: single.corrected,
    correction: single.correction,
    deviationBefore: single.deviationBefore,
    deviationAfter: single.deviationAfter,
    caps,
    targetParams: request.target,
    roomTarget: request.roomTarget ?? null,
    channels: null,
    fitMaxErrorDb: fit ? maxFitError(single.target, single.corrected) : null,
  }
}

function slug(value: string): string {
  const base = value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
  return base || 'room'
}

function browserProfile(name: string, input: RoomSaveInput, id = `room-${slug(name)}`): Profile {
  const bands = input.design.bands.map((band) => ({
    enabled: true,
    kind: (band.kind ?? 'peaking') as 'peaking' | 'lowShelf' | 'highShelf',
    frequencyHz: band.hz,
    gainDb: band.gainDb,
    q: band.q,
    channel: band.channel ?? ('both' as const),
  }))
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id,
    name,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: input.analysis.sampleRate,
      channelMap: ['L', 'R'],
    },
    correction: {
      mode: 'room',
      profileId: id,
      path: `room/${id}/profile.json`,
      sha256: 'a'.repeat(64),
      bands,
      preampDb: input.design.preampDb,
      channelDelayMs: input.design.channelDelayMs,
    },
    tone: {
      target: {
        preset: 'preference',
        params: input.design.targetParams,
        shape: { earGainDb: 0 },
      },
      userEq: defaultSettings(),
    },
    safety: {
      headroomDb: Math.max(0, -input.design.preampDb),
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [
      {
        source: `room/${id}/profile.json`,
        licence:
          input.analysis.kind === 'simulated'
            ? 'synthetic image-source simulation; no third-party data'
            : 'user-supplied measurement; source terms apply',
        retrievedAt: new Date().toISOString(),
        sha256: 'b'.repeat(64),
      },
    ],
  }
}

async function mockSaveProfile(input: RoomSaveInput): Promise<RoomSaveResult> {
  let profile = browserProfile(input.name, input)
  if (input.profileId) {
    const replaced = await api.profileGet(input.profileId).catch(() => null)
    if (replaced?.correction.mode !== 'room') {
      throw new ApiError({
        code: 'room.save.unknown_profile',
        message: `no room profile with id ${input.profileId}`,
      })
    }
    const next = browserProfile(replaced.name, input, replaced.id)
    profile = {
      ...next,
      output: replaced.output,
      correction: { ...next.correction, savedTargets: replaced.correction.savedTargets },
    } as Profile
  }
  const saved = await api.profileSave(profile)
  const activate = input.activate !== false
  if (activate) await api.profileActivate(saved.id)
  return {
    profile: saved,
    roomProfilePath: `room/${saved.id}/profile.json`,
    irPath: `room/${saved.id}/ir/impulse.wav`,
    irPaths: [`room/${saved.id}/ir/impulse.wav`],
    sha256: 'c'.repeat(64),
    activated: activate,
  }
}

/** Gentle downward tilt with 0 dB at 1 kHz: the browser mock's target curve. */
function mockTargetTilt(hz: number): number {
  return -Math.log2(hz / 1000)
}

const browserTargetCatalog: RoomCurveInfo[] = [
  {
    id: 'livingRoomWarm',
    name: 'Living-room warm',
    group: 'research',
    description: 'Based on Harman in-room preference research (Olive, Welti & McMullin, AES 2013).',
    evidence: 'Blind listening test',
    bestFor: 'Most music and films at home. The Neutrafi default.',
    watchOut: 'Listeners in the study differed by up to 17 dB in preferred bass.',
    pro: false,
    default: true,
  },
  {
    id: 'studioFlat',
    name: 'Studio flat',
    group: 'standards',
    description: 'Flat in-room response, the near-field studio convention.',
    evidence: 'Standard practice',
    bestFor: 'Desk monitors closer than about 1.2 m, and treated rooms.',
    watchOut: 'In normal rooms listeners rate flat as thin and bright.',
    pro: false,
    default: false,
  },
  {
    id: 'night',
    name: 'Night',
    group: 'addOn',
    description: 'Adds bass and a touch of treble as volume drops.',
    evidence: 'Add-on · dynamic',
    bestFor: 'Late night and low volume.',
    watchOut: 'It fades out as you turn up.',
    pro: false,
    default: false,
  },
]

function mockTargetCurve(target: RoomTargetSpec): RoomPoint[] {
  // Browser mock: the custom curve, or a gentle downward tilt with 0 dB at 1 kHz.
  const custom = target.custom
  return Array.from({ length: 96 }, (_, index) => {
    const hz = 20 * 1000 ** (index / 95)
    return { hz, db: custom ? interpolateDb(custom.points, hz) : mockTargetTilt(hz) }
  })
}

/** Browser mock of `parse_curve_text`: `frequency gain` lines, comments, one header. */
function browserParseCurve(text: string): CustomCurve {
  const fail = (message: string, line?: number): never => {
    throw new ApiError({ code: 'room.target.curve', message, line })
  }
  const points: { hz: number; db: number }[] = []
  let headerSeen = false
  text.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trim().replace(/^\uFEFF/, '')
    if (line === '' || /^(\*|#|;|\/\/|")/.test(line)) return
    const fields = line.includes(';')
      ? line.split(';').map((field) => field.trim().replace(',', '.'))
      : line.split(/[\s,]+/)
    const [hz, db] = fields.filter((field) => field !== '').map(Number)
    if (Number.isFinite(hz) && Number.isFinite(db)) {
      points.push({ hz, db })
    } else if (points.length === 0 && !headerSeen) {
      headerSeen = true
    } else {
      fail(`line ${index + 1} is not a frequency and gain pair: "${line}"`, index + 1)
    }
  })
  if (points.length < 2) fail(`a custom curve needs at least 2 points (got ${points.length})`)
  points.sort((a, b) => a.hz - b.hz)
  const offset = interpolateDb(points, 1000)
  const curve = { points: points.map((point) => ({ hz: point.hz, db: point.db - offset })) }
  if (!isValidCustomCurve(curve)) fail('points must be inside 10 Hz-24 kHz and ±30 dB, once each')
  return curve
}

function mockExportCurve(curve: CustomCurve): string {
  return [
    '* Neutrafi custom target, 0 dB at 1 kHz',
    ...curve.points.map((point) => `${point.hz.toFixed(3)} ${point.db.toFixed(3)}`),
    '',
  ].join('\n')
}

function browserRedesign(profileId: string, roomTarget: RoomTargetSpec): RoomDesignResult {
  const measured = mockRoomCurve('average')
  const target = measured.map((point) => ({ hz: point.hz, db: mockTargetTilt(point.hz) }))
  const correction = measured.map((point, index) =>
    Math.max(-12, Math.min(6, target[index].db - point.db)),
  )
  const corrected = measured.map((point, index) => ({
    hz: point.hz,
    db: point.db + correction[index],
  }))
  return {
    designId: nextId('design'),
    analysisId: profileId,
    sampleRate: 48_000,
    bands: [],
    preampDb: 0,
    measured,
    target,
    corrected,
    correction: measured.map((point, index) => ({ hz: point.hz, db: correction[index] })),
    deviationBefore: deviationFor(
      measured,
      measured.map((point) => point.db),
      target.map((point) => point.db),
    ),
    deviationAfter: deviationFor(
      measured,
      corrected.map((point) => point.db),
      target.map((point) => point.db),
    ),
    caps: {
      maxBoostDb: 6,
      maxCutDb: 12,
      maxBands: 16,
      minHz: 20,
      maxHz: 10_000,
      nullDepthDb: 6,
      nullWidthOctaves: 1 / 6,
      maxQ: 18,
      amount: 1,
    },
    targetParams: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
    channels: null,
    channelDelayMs: { left: 0, right: 0 },
    roomTarget,
    correctLevel: false,
  }
}

async function mockApplyTarget(profileId: string, roomTarget: RoomTargetSpec): Promise<Profile> {
  // Browser mock: a profile in the mock store keeps its name and filters.
  const stored = await api.profileGet(profileId).catch(() => null)
  if (stored?.correction.mode === 'room') {
    return api.profileSave({ ...stored, correction: { ...stored.correction, target: roomTarget } })
  }
  const design = browserRedesign(profileId, roomTarget)
  const saved = browserProfile('Room', {
    name: 'Room',
    analysis: browserAnalysis('simulated', 'Browser mock of a saved room', design.measured, 48_000),
    design,
  })
  if (saved.correction.mode === 'room') {
    saved.id = profileId
    saved.correction.profileId = profileId
    saved.correction.target = roomTarget
  }
  return saved
}

async function mockMicImport(text: string): Promise<RoomMicSummary> {
  const parsed = parseMicCalibration(text, 'calibration.txt')
  if (!parsed.ok) {
    const first = parsed.errors[0]
    throw new ApiError({
      code: 'room.mic.line',
      message: first?.message ?? 'Calibration file could not be parsed.',
      line: first?.line,
    })
  }
  const calibration = parsed.calibration
  const reference = calibration.points.reduce((best, point) =>
    Math.abs(point.hz - 1000) < Math.abs(best.hz - 1000) ? point : best,
  )
  return {
    model: calibration.model,
    serial: calibration.serial,
    orientation: calibration.orientation === null ? null : String(calibration.orientation),
    sensFactorDb: null,
    sensitivityDbfsAt94Db: calibration.sensitivityDb,
    minHz: calibration.lowHz,
    maxHz: calibration.highHz,
    pointCount: calibration.pointCount,
    points: calibration.points.map((point) => ({ hz: point.hz, db: point.db })),
    correction: calibration.points.map((point) => ({
      hz: point.hz,
      db: -(point.db - reference.db),
    })),
    polarity: 'response',
    sha256: await micFileSha256(text),
  }
}

const base64ToBytes = (text: string): Uint8Array =>
  Uint8Array.from(atob(text), (c) => c.charCodeAt(0))

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const roomCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  room_import_ir: (args) =>
    mockImportIr(
      new File([base64ToBytes(String(args.bytes)).buffer as ArrayBuffer], String(args.name)),
    ),
  room_simulate: (args) => mockSimulate(String(args.preset)),
  room_analyze_captures: (args) =>
    mockAnalyzeCaptures({
      surveyId: String(args.surveyId),
      handles: args.handles as string[],
      purpose: args.purpose as 'verify' | undefined,
    }),
  room_design: (args) => browserDesign(args.request as unknown as RoomDesignRequest),
  room_save_profile: (args) => mockSaveProfile(args.request as unknown as RoomSaveInput),
  room_export_camilla: () => exportNeedsDesktop(),
  room_export_wav: () => exportNeedsDesktop(),
  room_target_catalog: () => browserTargetCatalog.map((entry) => ({ ...entry })),
  room_target_curve: (args) => mockTargetCurve(args.roomTarget as RoomTargetSpec),
  room_target_parse_curve: (args) => browserParseCurve(String(args.text)),
  room_target_export_curve: (args) => mockExportCurve(args.curve as CustomCurve),
  room_redesign: (args) =>
    browserRedesign(String(args.profileId), args.roomTarget as RoomTargetSpec),
  room_apply_target: (args) =>
    mockApplyTarget(String(args.profileId), args.roomTarget as RoomTargetSpec),
  room_mic_import: (args) => mockMicImport(String(args.text)),
  room_phone_transfer: () =>
    Promise.reject(
      new ApiError({
        code: 'room.phone_transfer.desktop',
        message: 'Calibrating a phone needs the desktop app.',
      }),
    ),
  room_phone_level_check: () => phoneNeedsDesktop(),
}

function exportNeedsDesktop(): never {
  throw new ApiError({ code: 'room.export.desktop', message: 'Export needs the desktop app.' })
}

function phoneNeedsDesktop(): never {
  throw new ApiError({
    code: 'room.phone_level.desktop',
    message: 'Checking the level with the phone needs the desktop app.',
  })
}
