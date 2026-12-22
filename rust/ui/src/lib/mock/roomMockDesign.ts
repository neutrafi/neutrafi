import { ApiError } from '../api'
import { targetResponseDb } from '../target'
import type { SurveyRoomBand, SurveyRoomCaps, SurveyRoomDesign } from '../survey'
import { channelDelayFor } from '../survey'
import type { RoomDesignRequest, RoomDesignResult, RoomPoint } from '../roomApi'
import { browserAnalyses, nextId } from './roomMockAnalysis'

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

export function deviationFor(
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
    let value = 0
    for (const band of candidates) {
      const octaves = Math.log2(point.hz / band.hz)
      const sigma = 0.5 / band.q
      value += band.gainDb * Math.exp(-(octaves * octaves) / (2 * sigma * sigma))
    }
    return Math.max(-caps.maxCutDb, Math.min(caps.maxBoostDb, value))
  })
  if (Math.abs(gainTrimDb) > 1e-9) {
    // A high shelf at 5 Hz is a plain gain from 20 Hz up.
    candidates.push({
      hz: 5,
      gainDb: gainTrimDb,
      q: 0.7,
      kind: 'highShelf',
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
    correction: points.map((point, index) => ({
      hz: point.hz,
      db: correction[index] + gainTrimDb,
    })),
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

export function browserDesign(request: RoomDesignRequest): RoomDesignResult {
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
