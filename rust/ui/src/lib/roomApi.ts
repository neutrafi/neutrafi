import { ApiError, getCorrection, isTauri, profileGet } from './api'
import { deleteSurvey, restoreSurvey } from './capturePersistence'
import { measurementClient, normalizeMeasureError } from './measureApi'
import { testLevelDbfs } from './levelPrompts'
import type { SurveyEngine, SurveyEngineOptions, SurveyProviders } from './survey'
import { createDemoDraft, createSurveyEngineCore, measuredOutput } from './survey'
import {
  adaptAnalysis,
  adaptDesign,
  designForRoom,
  savedFromResult,
  surveyTargets,
} from './roomApiAdapt'
import {
  calibrationTextFor,
  earlierMicTexts,
  cancelSurveyCapture,
  capturePosition,
  importedMicFrom,
  levelReadingFrom,
  measurePreviousFilter,
  micFor,
  roomPhoneLevelCheck,
  verifyPosition,
} from './roomApiSurvey'
import {
  otherChannels,
  outputChannelFor,
  playAsBefore,
  playOnMeasuredChannels,
} from './measuredChannels'
import { getOutputsState } from './outputsApi'
import { roomAnalyzeCaptures, roomMicImport, roomSaveProfile, roomSimulate } from './roomApiRoom'

/**
 * Engine used by the survey. Browser mode is the mock; Tauri mode wraps the
 * mock state machine with real `nf-room` analysis/design/save hooks.
 */
export function createSurveyEngine(options: SurveyEngineOptions = {}): SurveyEngine {
  // The room functions below choose Tauri commands or browser mocks at call
  // time, so the same survey adapter works on both sides of the bridge.
  const providers: SurveyProviders = {
    listInputs: () => measurementClient.listInputs(),
    permission: () => measurementClient.permission(),
    requestPermission: () => measurementClient.requestPermission(),
    defaultOutput: () => measurementClient.defaultOutput(),
    async levelCheck(draft, onLevel) {
      // A phone mic is checked through its stream; the browser preview keeps the mock below.
      if (draft.setup.micSource === 'phone' && isTauri) {
        return levelReadingFrom(
          await roomPhoneLevelCheck({
            outputUid: draft.setup.outputUid,
            outputChannel: outputChannelFor('left', draft.setup.outputPair ?? 0),
            levelDbfs: testLevelDbfs(draft),
            sampleRate: draft.setup.sampleRate || 48_000,
          }),
        )
      }
      const check = await measurementClient.levelCheck(
        {
          outputUid: draft.setup.outputUid,
          outputChannel: outputChannelFor('left', draft.setup.outputPair ?? 0),
          inputUid: draft.setup.inputUid,
          sampleRate: draft.setup.sampleRate || 48_000,
          levelDbfs: testLevelDbfs(draft),
          burstS: 2,
        },
        { onLevel: (level) => onLevel?.(level.rmsDbfs) },
      )
      return levelReadingFrom(check)
    },
    capture: (draft, point, channel, onLevel, onProgress) =>
      capturePosition(draft, point, channel, onLevel, onProgress),
    cancelCapture: (draft) => cancelSurveyCapture(draft),
    restore: (draft) => restoreSurvey(draft.id),
    release: (draft) => deleteSurvey(draft.id),
    async playOnMeasured(draft) {
      try {
        return await playOnMeasuredChannels(draft)
      } catch (error: unknown) {
        const other = otherChannels(draft, await getOutputsState())
        throw new ApiError({
          code: 'room.verify.other_channels',
          message:
            `${other ?? ''} ${normalizeMeasureError(error).message} The room is saved.`.trim(),
        })
      }
    },
    playAsBefore,
    measurePrevious: (draft, refinedId) => measurePreviousFilter(draft, refinedId),
    async verify(draft, design, previous) {
      // Saving a room does not turn the switch on, and the sweep plays through it.
      if (!(await getCorrection()).settings.enabled) {
        throw new ApiError({
          code: 'room.verify.correction_off',
          message:
            'Neutrafi is off, so the sweep would measure the room without correction. Turn Neutrafi on, then verify again.',
        })
      }
      return verifyPosition(draft, design, undefined, previous)
    },
    async importMic(text, fileName) {
      return importedMicFrom(await roomMicImport(text), fileName, text)
    },
    async roomTarget(profileId) {
      const { correction } = await profileGet(profileId)
      return correction.mode === 'room' ? (correction.target ?? null) : null
    },
    async analyze(draft, captures) {
      if (captures.length === 0) {
        throw new ApiError({
          code: 'room.analyze.empty',
          message: 'No recordings for this survey. Measure the seat again.',
        })
      }
      const analysis = await roomAnalyzeCaptures({
        surveyId: draft.id,
        handles: captures.map((capture) => capture.handle),
        micText: calibrationTextFor(draft),
        earlierMicTexts: earlierMicTexts(draft, captures),
      })
      return { analysis: adaptAnalysis(analysis, draft) }
    },
    async design(draft, analysis) {
      if (!analysis.room) {
        throw new ApiError({
          code: 'room.design.no_analysis',
          message: 'No measured analysis to design from. Measure the seat again.',
        })
      }
      const design = await designForRoom(analysis.room, draft)
      return adaptDesign(design, draft)
    },
    async demo(draft) {
      const demoDraft = createDemoDraft(draft)
      const analysis = await roomSimulate('medium-room')
      const design = await designForRoom(analysis, demoDraft)
      return {
        draft: demoDraft,
        analysis: adaptAnalysis(analysis, demoDraft),
        design: adaptDesign(design, demoDraft),
      }
    },
    async save({ draft, analysis, design, profileId }) {
      if (!analysis?.room || !design?.room) {
        throw new Error('Run analysis and design before saving a room profile.')
      }
      const result = await roomSaveProfile({
        name: draft.name.trim() || 'Room',
        profileId,
        analysis: analysis.room,
        design: design.room,
        mic: micFor(draft),
        output: measuredOutput(draft) ?? undefined,
        savedTargets: surveyTargets(draft),
      })
      return savedFromResult(result, draft, analysis, design)
    },
  }
  return createSurveyEngineCore({ ...options, providers })
}

export {
  cancelSurveyCapture,
  capturePosition,
  micFor,
  verifyPosition,
  weakestBandSnr,
} from './roomApiSurvey'
export {
  roomAnalyzeCaptures,
  roomApplyTarget,
  roomDesign,
  roomExportCamillaFile,
  roomExportWavFile,
  roomImportIrFile,
  roomMicImport,
  roomRedesign,
  roomSaveProfile,
  roomTargetCatalog,
  roomTargetCurve,
  roomTargetExportCurve,
  roomTargetParseCurve,
} from './roomApiRoom'
export type {
  PhoneTransferResult,
  RoomAnalysis,
  RoomAnalyzeInput,
  RoomConvergence,
  RoomCurveGroup,
  RoomCurveInfo,
  RoomDesignRequest,
  RoomDesignResult,
  RoomMicSummary,
  RoomPoint,
  RoomSaveInput,
  RoomSaveResult,
  RoomTargetSpec,
} from './roomApiTypes'
export {
  adaptAnalysis,
  mergeSpotChannels,
  micCalibrationFromSummary,
  roomPhoneTransfer,
} from './roomApiAdapt'
