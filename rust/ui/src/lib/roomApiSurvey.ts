import { call, ApiError, isTauri } from './api'
import * as api from './api'
// eslint-disable-next-line no-restricted-imports -- browser preview keeps its recordings in local storage
import { saveMockCapture } from './mock/capture'
import { otherChannels, outputChannelFor } from './measuredChannels'
import { getOutputsState } from './outputsApi'
import { followPhoneSweep } from './phoneSweep'
import type {
  MeasureBandSnr,
  MeasureDone,
  MeasureLevelCheck,
  MeasureTake,
  MeasureWarning,
} from './measureApi'
import { measurementClient } from './measureApi'
import { loadMicLibrary, savedMicFor } from './micLibrary'
import { testLevelDbfs } from './levelPrompts'
import { roomTargetValues, targetResponsePoints } from './target'
import type {
  CaptureSummary,
  CorrectionDesign,
  ImportedMicInfo,
  LevelReading,
  SeatResponse,
  SurveyCapture,
  SurveyCaptureOutcome,
  SurveyChannel,
  SurveyDraft,
  SurveyPoint,
  SurveyVerificationOutcome,
  VerificationResult,
} from './survey'
import { curveDeviation, measuredOutput, timingInUse } from './survey'
import { FLAT_PROFILE_ID } from './profiles'
import { outputSounds } from './soundsApi'
import { sweepStopped } from './survey/engineTasks'
import { releaseRecordings } from './survey/refineDiscard'
import { currentMicFile, micFileOfSpot } from './survey/surveyMic'
import { isMeasuredTwice, phoneTakesDisagree } from './takeCheck'
import type { RoomMicSummary, RoomSaveInput } from './roomApiTypes'
import { mergeSpotChannels } from './roomApiAdapt'
import { roomAnalyzeCaptures } from './roomApiRoom'

/** The level check through the phone's mic stream (desktop only; needs live locating). */
export async function roomPhoneLevelCheck(request: {
  outputUid: string
  outputChannel: number | null
  levelDbfs: number
  sampleRate: number
}): Promise<MeasureLevelCheck> {
  return call<MeasureLevelCheck>('room_phone_level_check', { request })
}

export function levelReadingFrom(check: MeasureLevelCheck): LevelReading {
  const noiseFloorDb = check.noiseFloorDbfs ?? -70
  const snrDb = check.snrDb ?? Math.max(0, check.rmsDbfs - noiseFloorDb)
  const base = {
    levelDb: check.rmsDbfs,
    noiseFloorDb,
    snrDb,
    bands: check.bands,
    driftMs: 0,
    clipping: check.clipped ? 'input clipped' : 'none',
  }
  if (check.clipped) {
    return {
      ...base,
      state: 'clipping',
      title: 'The input is clipping.',
      fix: 'Lower the interface gain by 6 dB and check again.',
    }
  }
  // Suppression also makes the test sound too quiet, so it is named first.
  if (check.processed) {
    return {
      ...base,
      state: 'processed',
      title: 'The microphone changes the sound.',
      fix: 'Turn off noise suppression, echo cancellation and automatic gain for it, or use another microphone.',
    }
  }
  if (check.rmsDbfs < -40) {
    return {
      ...base,
      state: 'too-quiet',
      title: 'The mic hears almost nothing.',
      fix: 'Raise the interface gain or choose another input.',
    }
  }
  if (snrDb < 20) {
    return {
      ...base,
      state: 'noisy',
      title: 'Noise is too high for a clean sweep.',
      fix: 'Pause HVAC or close the window, then check again.',
    }
  }
  return {
    ...base,
    state: 'good',
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
  }
}

function loopbackChannelFor(draft: SurveyDraft): number | null {
  return timingInUse(draft.setup) === 'loopback' ? 1 : null
}

/** The take with the weakest bass SNR, which decides whether a spot is measured again (W9). */
export function weakestBandSnr(takes: MeasureTake[]): MeasureBandSnr | null {
  let weakest: MeasureBandSnr | null = null
  for (const take of takes) {
    if (take.bandSnr && (!weakest || take.bandSnr.lowDb < weakest.lowDb)) weakest = take.bandSnr
  }
  return weakest
}

/** Below this bass SNR (30–300 Hz) a take counts as noisy (W9). */
const BASS_SNR_MIN_DB = 20

/** Warnings that make a sweep useless: the microphone changed the sound itself. */
const REFUSED_WARNINGS = ['measure.processed_mic', 'measure.takes_disagree']

/** Judged per sweep: a spot has one for each speaker, and either can be lost. */
function captureFailure(done: MeasureDone): MeasureWarning | null {
  if (done.clipped) {
    return {
      code: 'measure.clipped',
      message:
        'The recording clipped, so it was discarded. Turn the speakers down a little and measure this spot again.',
    }
  }
  const refused = done.warnings?.find((warning) => REFUSED_WARNINGS.includes(warning.code))
  if (refused) return refused
  if (done.tooQuiet) {
    return {
      code: 'measure.too_quiet',
      message:
        'The sweep was too quiet to trust. Turn the speakers up a little and measure this spot again.',
    }
  }
  const bandSnr = done.bandSnr ?? weakestBandSnr(done.takes)
  if (bandSnr && bandSnr.lowDb < BASS_SNR_MIN_DB) {
    return {
      code: 'measure.too_noisy',
      message:
        'The room noise hid the bass of this sweep. Check that the speaker plays, quiet the room, then measure this spot again.',
    }
  }
  return null
}

/** Counts each Stop, which can fall between two sweeps where the desktop has nothing to end. */
let stops = 0

/** Returns a check that throws once a Stop came after this call. */
function watchStop(): () => void {
  const before = stops
  return () => {
    if (stops !== before) throw sweepStopped()
  }
}

/** The phone records one sweep; progress follows the desktop's. */
async function phoneSweep(
  request: Parameters<typeof api.remoteSurveyCapture>[0],
  onProgress?: (progress: number) => void,
): Promise<MeasureDone> {
  const stop = onProgress ? await followPhoneSweep(request.pointId, onProgress) : null
  try {
    return await api.remoteSurveyCapture(request)
  } finally {
    stop?.()
  }
}

/** The phone records a sweep, or two equal ones that must agree. The later one is kept. */
async function phoneCapture(
  request: Parameters<typeof api.remoteSurveyCapture>[0],
  twice: boolean,
  onProgress?: (progress: number) => void,
): Promise<MeasureDone> {
  if (!twice) return phoneSweep(request, onProgress)
  const goOn = watchStop()
  const first = await phoneSweep(request, (progress) => onProgress?.(progress / 2))
  if (!first.capture || captureFailure(first)) return first
  try {
    goOn()
    const second = await phoneSweep(request, (progress) => onProgress?.(0.5 + progress / 2))
    const warning = second.capture && phoneTakesDisagree(first.capture, second.capture)
    return warning ? { ...second, warnings: [...(second.warnings ?? []), warning] } : second
  } catch (error: unknown) {
    // Without its second sweep the spot is not measured, so the first is not kept.
    releaseRecordings(request.draftId, [first.capture.handle])
    throw error
  }
}

/** Every microphone without a loopback gets these. Setup and Results name the timing in use. */
const TIMING_WARNINGS = ['measure.no_drift_reference', 'measure.usb_mic_without_reference']

/** Measure one spot: the phone records when it is the mic, else the wired input. */
export async function capturePosition(
  draft: SurveyDraft,
  point: SurveyPoint,
  channel: SurveyChannel,
  onLevel?: (levelDb: number) => void,
  onProgress?: (progress: number) => void,
  keepLiveProcessing = false,
): Promise<SurveyCaptureOutcome> {
  const label = point.note ?? `Spot ${point.label}`
  const twice = !keepLiveProcessing && isMeasuredTwice(draft, point)
  // A check plays as music does: the live chain sends it to the channels of the route.
  const pair = keepLiveProcessing ? 0 : (draft.setup.outputPair ?? 0)
  const swapped = !keepLiveProcessing && draft.setup.outputSwapped
  const outputChannel = outputChannelFor(channel, pair, swapped)
  const done = await (draft.setup.micSource === 'phone'
    ? // The phone records; the desktop plays the sweep on the same outputs a wired mic would.
      phoneCapture(
        {
          draftId: draft.id,
          pointId: point.id,
          channel,
          label,
          outputUid: draft.setup.outputUid,
          outputRoute: channel === 'both' ? [pair, pair + 1] : [outputChannel],
          levelDbfs: testLevelDbfs(draft),
          keepLiveProcessing,
        },
        twice,
        onProgress,
      )
    : measurementClient.capture(
        {
          outputUid: draft.setup.outputUid,
          outputChannel,
          outputRoute: channel === 'both' ? [pair, pair + 1] : undefined,
          inputUid: draft.setup.inputUid,
          inputChannel: 0,
          loopbackChannel: loopbackChannelFor(draft),
          sampleRate: draft.setup.sampleRate || 48_000,
          durationS: 5,
          levelDbfs: testLevelDbfs(draft),
          repeats: twice ? 2 : 1,
          keepLiveProcessing,
          capture: {
            surveyId: draft.id,
            pointId: point.id,
            label,
            channel,
          },
        },
        {
          onLevel: (level) => onLevel?.(level.rmsDbfs),
          onProgress: (progress) => onProgress?.(progress.fraction),
        },
      ))
  const stored = done.capture
  const failure = captureFailure(done)
  if (failure) {
    // The desktop stored the sweep before it was judged.
    if (stored) releaseRecordings(draft.id, [stored.handle])
    throw new ApiError(failure)
  }
  if (!stored) {
    throw new ApiError({
      code: 'measure.no_signal',
      message: 'The measurement finished without a usable impulse response.',
    })
  }
  const storedChannel: SurveyChannel =
    stored.channel === 'left' || stored.channel === 'right' || stored.channel === 'both'
      ? stored.channel
      : channel
  const warnings = (done.warnings ?? []).filter(({ code }) => !TIMING_WARNINGS.includes(code))
  const drift = stored.driftPpm === null ? null : `${stored.driftPpm.toFixed(1)} ppm`
  const channelName = storedChannel === 'left' ? 'L' : storedChannel === 'right' ? 'R' : 'Both'
  const message = [
    `Spot ${point.label} ${channelName} accepted`,
    stored.snrDb === null ? null : `${stored.snrDb.toFixed(0)} dB SNR`,
    drift ? `drift ${drift}` : null,
    warnings.length > 0 ? `${warnings.length} warning${warnings.length === 1 ? '' : 's'}` : null,
  ]
    .filter(Boolean)
    .join(' · ')
  const capture: SurveyCapture = {
    handle: stored.handle,
    pointId: point.id,
    label,
    channel: storedChannel,
    sampleRate: stored.sampleRate,
    preview: stored.preview,
    peakDb: stored.peakDb,
    levelDb: stored.levelDb,
    directDelayMs: stored.directDelayMs,
    snrDb: stored.snrDb,
    rt60S: stored.rt60S,
    driftPpm: stored.driftPpm,
    driftWarning: stored.driftWarning,
    clipped: stored.clipped,
  }
  if (!isTauri && !keepLiveProcessing) saveMockCapture(draft.id, capture)
  const summary: CaptureSummary = {
    pointId: point.id,
    channel: storedChannel,
    handle: stored.handle,
    accepted: true,
    message,
    sampleRate: stored.sampleRate,
    preview: stored.preview,
    peakDb: stored.peakDb,
    levelDb: stored.levelDb,
    directDelayMs: stored.directDelayMs,
    snrDb: stored.snrDb,
    rt60S: stored.rt60S,
    driftPpm: stored.driftPpm,
    driftWarning: stored.driftWarning,
    clipped: done.clipped,
    tooQuiet: done.tooQuiet,
    warnings,
  }
  return {
    capture,
    summary,
    analysisHint: {
      directDelayMs: stored.directDelayMs,
      snrDb: stored.snrDb,
      rt60S: stored.rt60S,
    },
  }
}

/** Stop the capture or the level check in flight, on whichever mic records it. */
export async function cancelSurveyCapture(draft: SurveyDraft): Promise<void> {
  stops += 1
  // This computer plays the test sound of a phone's level check too.
  const played = measurementClient.cancel()
  if (draft.setup.micSource === 'phone') await api.remoteSurveyCaptureCancel()
  await played
}

function verificationOutcome(
  after: { rms100To300Db: number },
  before: { rms100To300Db: number },
): 'pass' | 'marginal' | 'fail' {
  if (after.rms100To300Db <= 2.0 && after.rms100To300Db <= before.rms100To300Db) return 'pass'
  if (after.rms100To300Db <= 3.0 || after.rms100To300Db < before.rms100To300Db) return 'marginal'
  return 'fail'
}

function rowState(pass: boolean, marginal: boolean): 'pass' | 'marginal' | 'fail' {
  return pass ? 'pass' : marginal ? 'marginal' : 'fail'
}

/** Sweep the main seat through live audio. Nothing of it is kept. */
async function sweepSeat(
  draft: SurveyDraft,
  name: 'verify' | 'previous',
  goOn: () => void,
  onProgress?: (progress: number) => void,
) {
  const other = otherChannels(draft, await getOutputsState())
  if (other) {
    throw new ApiError({
      code: 'room.verify.other_channels',
      message: `${other} The room is saved. Use Re-verify in Calibrate to play on those channels and check it.`,
    })
  }
  const micText = calibrationTextFor(draft)
  const seat = draft.points[0]
  // A separate position id keeps this sweep from overwriting the seat IRs the
  // saved profile and its design were built from.
  const point: SurveyPoint = { ...seat, id: `${seat.id}-${name}` }
  const channels: SurveyChannel[] =
    draft.setup.channelMode === 'both' ? ['both'] : ['left', 'right']
  const handles: string[] = []
  let clipped = 0
  try {
    for (const [index, channel] of channels.entries()) {
      goOn()
      const { capture } = await capturePosition(
        draft,
        point,
        channel,
        undefined,
        (fraction) => onProgress?.(Math.round(((index + fraction) / channels.length) * 100)),
        true,
      )
      if (!capture) {
        throw new ApiError({
          code: 'measure.no_signal',
          message: 'The verification sweep produced no impulse response.',
        })
      }
      handles.push(capture.handle)
      if (capture.clipped) clipped += 1
    }
    const analysis = await roomAnalyzeCaptures({
      surveyId: draft.id,
      handles,
      micText,
      purpose: name,
    })
    return { analysis, clipped }
  } finally {
    // The sweep is never part of the saved survey's recordings.
    if (handles.length > 0) {
      await call('capture_release_handles', { surveyId: draft.id, handles }).catch(() => undefined)
    }
  }
}

/**
 * The main seat through the filter that a new one is about to replace: the
 * refined room's own, or else the one the measured output uses. Null without one.
 */
export async function measurePreviousFilter(
  draft: SurveyDraft,
  refinedId?: string,
): Promise<SeatResponse | null> {
  const goOn = watchStop()
  const output = measuredOutput(draft)
  const { playing, sounds } = await outputSounds()
  const used = sounds[output ?? playing ?? '']?.correction ?? null
  const id = refinedId ?? used
  if (!id) return null
  if (id !== used) await api.profileActivate(id, output)
  try {
    const { analysis } = await sweepSeat(draft, 'previous', goOn)
    return {
      average: analysis.magnitude,
      left: analysis.channels?.left?.magnitude ?? null,
      right: analysis.channels?.right?.magnitude ?? null,
    }
  } finally {
    // Saving turns the new filter on; until then the person hears what they chose.
    if (id !== used) await api.profileActivate(used ?? FLAT_PROFILE_ID, output)
  }
}

/**
 * Check the saved filter at the main seat. It is compared with `previous`, the
 * same seat through the filter before it, or else with the room without one.
 */
export async function verifyPosition(
  draft: SurveyDraft,
  design: CorrectionDesign | null,
  onProgress?: (progress: number) => void,
  previous: SeatResponse | null = null,
): Promise<SurveyVerificationOutcome> {
  if (!design?.room) {
    throw new ApiError({
      code: 'room.verify.no_design',
      message: 'Design and save the correction before verifying it.',
    })
  }
  const seat = draft.points[0]
  const { analysis, clipped } = await sweepSeat(draft, 'verify', watchStop(), onProgress)
  const target =
    design.room.target.length > 0
      ? design.room.target
      : targetResponsePoints(roomTargetValues(draft.targetValues))
  // The check hears one seat. The average of every spot is smoother, so against
  // it a seat that got better can look worse.
  const own = previous ?? (design.room.seat?.pointId === seat.id ? design.room.seat : null)
  const [seatBefore] = mergeSpotChannels(
    own?.left ? [{ pointId: seat.id, magnitude: own.left }] : [],
    own?.right ? [{ pointId: seat.id, magnitude: own.right }] : [],
  )
  const seatCurve = previous?.average ?? seatBefore?.magnitude
  const beforeCurve = seatCurve ?? design.room.measured
  const before = seatCurve ? curveDeviation(seatCurve, target) : design.room.deviationBefore
  const measured = analysis.magnitude
  const after = curveDeviation(measured, target)
  const predicted = design.room.deviationAfter
  const result = verificationOutcome(after, before)
  const rt60S = analysis.rt60?.rt60S ?? null
  const clipping = clipped === 0 ? 'none' : `${clipped} capture${clipped === 1 ? '' : 's'} clipped`
  const channelCurves =
    design.room.channels && analysis.channels
      ? {
          left:
            design.room.channels.left && analysis.channels.left
              ? {
                  before: own?.left ?? design.room.channels.left.measured,
                  after: analysis.channels.left.magnitude,
                  target: design.room.channels.left.target,
                }
              : undefined,
          right:
            design.room.channels.right && analysis.channels.right
              ? {
                  before: own?.right ?? design.room.channels.right.measured,
                  after: analysis.channels.right.magnitude,
                  target: design.room.channels.right.target,
                }
              : undefined,
        }
      : undefined
  const rows: VerificationResult['rows'] = [
    {
      label: 'RMS 100–300 Hz',
      before: `${before.rms100To300Db.toFixed(2)} dB`,
      after: `${after.rms100To300Db.toFixed(2)} dB`,
      state: rowState(result === 'pass', result === 'marginal'),
    },
    {
      label: 'RMS 20–200 Hz',
      before: `${before.rms20To200Db.toFixed(2)} dB`,
      after: `${after.rms20To200Db.toFixed(2)} dB`,
      state: rowState(
        after.rms20To200Db <= before.rms20To200Db,
        after.rms20To200Db <= before.rms20To200Db * 1.25,
      ),
    },
    {
      label: 'RMS 200 Hz–10 kHz',
      before: `${before.rms200To10kDb.toFixed(2)} dB`,
      after: `${after.rms200To10kDb.toFixed(2)} dB`,
      state: rowState(
        after.rms200To10kDb <= before.rms200To10kDb,
        after.rms200To10kDb <= before.rms200To10kDb * 1.25,
      ),
    },
  ]
  if (rt60S !== null) {
    rows.push({
      label: 'RT60',
      before: 'not corrected',
      after: `${rt60S.toFixed(2)} s`,
      state: 'pass',
    })
  }
  return {
    verification: {
      outcome: result,
      comparedWith: previous ? 'previous' : 'uncorrected',
      rmsBeforeDb: before.rms100To300Db,
      rmsAfterDb: after.rms100To300Db,
      spatialBeforeDb: before.rms200To10kDb,
      spatialAfterDb: after.rms200To10kDb,
      rt60S,
      clipping,
      note:
        result === 'pass'
          ? `Measured with the saved correction active. 100–300 Hz deviation improved to ${after.rms100To300Db.toFixed(2)} dB (predicted ${predicted.rms100To300Db.toFixed(2)} dB).`
          : result === 'marginal'
            ? `Measured with the saved correction active. 100–300 Hz deviation is ${after.rms100To300Db.toFixed(2)} dB; the predicted ${predicted.rms100To300Db.toFixed(2)} dB was not fully reached. Check the mic position and room changes.`
            : `Measured with the saved correction active, but 100–300 Hz deviation is ${after.rms100To300Db.toFixed(2)} dB against ${before.rms100To300Db.toFixed(2)} dB before. Keep the previous filter and re-run the survey.`,
      rows,
      curves: {
        before: beforeCurve.length > 0 ? beforeCurve : measured,
        after: measured,
        target,
        channels: channelCurves,
      },
    },
  }
}

export function importedMicFrom(
  summary: RoomMicSummary,
  fileName: string,
  calibrationText: string,
): ImportedMicInfo {
  const value = summary.orientation
  const orientation =
    value === '0' || value === '30' || value === '90' ? (Number(value) as 0 | 30 | 90) : null
  return {
    fileName,
    model: summary.model ?? fileName.replace(/\.[^.]+$/, ''),
    serial: summary.serial,
    orientation,
    pointCount: summary.pointCount,
    minHz: summary.minHz,
    maxHz: summary.maxHz,
    calibrationText,
  }
}

/** The calibration text of the mic that measures `draft`; null for an uncalibrated mic. */
export function calibrationTextFor(draft: SurveyDraft): string | null {
  return micFileText(currentMicFile(draft))
}

/** The calibration texts of recordings that an earlier mic of the survey made, by handle. */
export function earlierMicTexts(
  draft: SurveyDraft,
  captures: SurveyCapture[],
): Record<string, string | null> {
  const current = currentMicFile(draft)
  return Object.fromEntries(
    captures
      .map(({ handle, pointId }) => ({ handle, file: micFileOfSpot(draft, pointId) }))
      .filter(({ file }) => file !== current)
      .map(({ handle, file }) => [handle, micFileText(file)]),
  )
}

function micFileText(imported: ImportedMicInfo | null): string | null {
  if (!imported) return null
  const text = imported.calibrationText ?? savedMicFor(loadMicLibrary(), imported)?.calibrationText
  if (!text) {
    // Going on would treat a calibrated microphone as flat without saying so.
    throw new ApiError({
      code: 'room.mic.missing',
      message: `The calibration file “${imported.fileName}” is missing. Add it again on the Microphones page, then try again.`,
    })
  }
  return text
}

/** The mic metadata attached to a saved room profile: the mic that measured the seat. */
export function micFor(draft: SurveyDraft): RoomSaveInput['mic'] {
  const orientation = String(draft.orientation)
  const file = micFileOfSpot(draft, draft.points[0].id)
  const calibrationText = micFileText(file)
  if (calibrationText === null || !file) return { orientation }
  return {
    model: file.model,
    serial: file.serial ?? undefined,
    orientation,
    calibrationText,
  }
}
