import { REMOTE_STATUS_EVENT } from './remoteEvents'
import { isTauri, transport } from './transport'
import type {
  AudioStatus,
  CheckSettings,
  CheckSnapshot,
  CorrectionSettings,
  CorrectionSnapshot,
  CustomCurve,
  EqExportFormat,
  EqImport,
  EqLibraryDraft,
  EqLibraryEntry,
  GlobalEq,
  HeadphoneCorrection,
  Profile,
  ProfileList,
  RemoteDevices,
  RemotePairing,
  RemoteStatus,
  RemoteSurveyResume,
  RemoteSurveyStatus,
  TargetParams,
  TargetShape,
  UiState,
} from '../types'
import type { MeasureDone } from './measureApi'

export { isTauri }

/** Structured backend error (`{ code, message, line? }`). */
export interface ApiErrorPayload {
  code: string
  message: string
  line?: number
}

export class ApiError extends Error {
  readonly code: string
  readonly line?: number

  constructor(payload: ApiErrorPayload) {
    super(payload.message)
    this.name = 'ApiError'
    this.code = payload.code
    this.line = payload.line
  }
}

function normalizeError(error: unknown): ApiError {
  if (error instanceof ApiError) return error
  if (typeof error === 'object' && error !== null) {
    const payload = error as Partial<ApiErrorPayload>
    const message =
      typeof payload.message === 'string' && payload.message ? payload.message : String(error)
    return new ApiError({
      code: typeof payload.code === 'string' && payload.code ? payload.code : 'error',
      message,
      line: typeof payload.line === 'number' ? payload.line : undefined,
    })
  }
  return new ApiError({ code: 'error', message: String(error) })
}

export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await transport.invoke<T>(command, args)
  } catch (error) {
    throw normalizeError(error)
  }
}

/** Subscribe to a backend event; the browser mock never emits one. */
export const subscribe = <T>(event: string, onEvent: (payload: T) => void) =>
  transport.listen<T>(event, onEvent)

// The EQ commands take an output, by device or group id. Null is the one that plays.

export const getState = (output: string | null = null): Promise<UiState> =>
  call<UiState>('get_state', { output })

export const setSettings = (settings: GlobalEq, output: string | null = null): Promise<UiState> =>
  call<UiState>('set_settings', { settings, output })

/** Load a library entry, or a new EQ for a null entry, in place of the EQ. */
export const eqLoad = (
  settings: GlobalEq,
  entryId: string | null,
  output: string | null = null,
): Promise<UiState> => call<UiState>('eq_load', { settings, entryId, output })

/** Record which library entry the EQ belongs to. The sound does not change. */
export const eqSetEntry = (
  entryId: string | null,
  output: string | null = null,
): Promise<UiState> => call<UiState>('eq_set_entry', { entryId, output })

/** Play another EQ for the A/B, or the user's again for null. Changes and saves nothing. */
export const eqAudition = (settings: GlobalEq | null): Promise<void> =>
  call<void>('eq_audition', { settings })

export const applyApo = (text: string, output: string | null = null): Promise<UiState> =>
  call<UiState>('apply_apo', { text, output })

export const exportApo = (output: string | null = null): Promise<string> =>
  call<string>('export_apo', { output })

export const reset = (output: string | null = null): Promise<UiState> =>
  call<UiState>('reset', { output })

export const audioStatus = (): Promise<AudioStatus> => call<AudioStatus>('audio_status')

export const startAudio = (): Promise<AudioStatus> => call<AudioStatus>('start_audio')

export const stopAudio = (): Promise<AudioStatus> => call<AudioStatus>('stop_audio')

export const restartAudio = (): Promise<AudioStatus> => call<AudioStatus>('restart_audio')

/** Run the elevated Windows effect setup for one output. */
export const effectSetup = (outputId: string): Promise<void> =>
  call<void>('effect_setup', { outputId })

/** First launch explained the system audio question: audio may start by itself now. */
export const audioExplained = (): Promise<void> => call<void>('audio_explained')

export const profileList = (): Promise<ProfileList> => call<ProfileList>('profile_list')

export const profileGet = (id: string): Promise<Profile> => call<Profile>('profile_get', { id })

export const profileSave = (profile: Profile): Promise<Profile> =>
  call<Profile>('profile_save', { profile })

export const profileDelete = (id: string): Promise<ProfileList> =>
  call<ProfileList>('profile_delete', { id })

/** Give an output, or with null the one that plays, the correction of a profile. */
export const profileActivate = (id: string, output: string | null = null): Promise<Profile> =>
  call<Profile>('profile_activate', { id, output })

/** Restore the saved earlier or refined filter of a room profile. Its outputs play it. */
export const restoreProfileVersion = (
  profileId: string,
  version: 'previous' | 'refined',
): Promise<Profile> => call<Profile>('room_restore_profile', { profileId, version })

/** Whether a saved room profile still has the design input a check needs. */
export const roomHasDesignInput = (profileId: string): Promise<boolean> =>
  call<boolean>('room_has_design_input', { profileId })

/** Write a stored profile to a file chosen in the Save panel. */
export const profileExport = (id: string, path: string): Promise<void> =>
  call<void>('profile_export', { id, path })

/** Read and validate a profile file. Saves nothing. */
export const profileImport = (path: string): Promise<Profile> =>
  call<Profile>('profile_import', { path })

/** Save a new profile. Fails rather than replace one with the same id. */
export const profileCreate = (profile: Profile): Promise<Profile> =>
  call<Profile>('profile_create', { profile })

export const targetSample = (
  params: TargetParams,
  points: number[],
  shape?: TargetShape,
): Promise<number[]> => call<number[]>('target_sample', { params, points, shape })

export const headphoneImportText = (text: string, name: string): Promise<HeadphoneCorrection> =>
  call<HeadphoneCorrection>('headphone_import_text', { text, name })

/** The Correction stage as it plays, or as it would play on `output`. */
export const getCorrection = (output: string | null = null): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('get_correction', { output })

/** The main switch, named Neutrafi: correction, target and EQ on every output. */
export const neutrafiSetEnabled = (enabled: boolean): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('neutrafi_set_enabled', { enabled })

/** Play an unsaved design in place of the active profile's, or `null` to end that. */
export const correctionSetPreview = (
  settings: CorrectionSettings | null,
): Promise<CorrectionSnapshot> => call<CorrectionSnapshot>('correction_set_preview', { settings })

/** `keepEq` takes out the correction only, for the controls that compare it. */
export const correctionSetBypass = (
  bypassed: boolean,
  keepEq = false,
): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('correction_set_bypass', { bypassed, keepEq })

export const correctionSetCompareOffset = (offsetDb: number | null): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('correction_set_compare_offset', { offsetDb })

export const correctionCompareOffsetDb = (
  frequenciesHz: number[],
  beforeDb: number[],
  afterDb: number[],
): Promise<number> =>
  call<number>('correction_compare_offset_db', { frequenciesHz, beforeDb, afterDb })

export const checkGet = (): Promise<CheckSnapshot> => call<CheckSnapshot>('check_get')

export const checkSet = (settings: CheckSettings): Promise<CheckSnapshot> =>
  call<CheckSnapshot>('check_set', { settings })

export const checkClear = (): Promise<CheckSnapshot> => call<CheckSnapshot>('check_clear')

/** Subscribe to Remote status changes from the backend. */
export const subscribeRemoteStatus = (onChange: () => void): Promise<() => void> =>
  subscribe<void>(REMOTE_STATUS_EVENT, onChange)

export const remoteStatus = (): Promise<RemoteStatus> => call<RemoteStatus>('remote_status')

export const remoteEnable = (remember = false): Promise<RemoteStatus> =>
  call<RemoteStatus>('remote_enable', { remember })

export const remoteDisable = (remember = false): Promise<RemoteStatus> =>
  call<RemoteStatus>('remote_disable', { remember })

export const remotePairingStart = (): Promise<RemotePairing> =>
  call<RemotePairing>('remote_pairing_start')

/** Allow the phone that waits, or not. Does nothing once the question has ended. */
export const remotePairingAnswer = (id: number, allow: boolean): Promise<void> =>
  call<void>('remote_pairing_answer', { id, allow })

export const remoteDevicesList = (): Promise<RemoteDevices> =>
  call<RemoteDevices>('remote_devices_list')

export const remoteDevicesRevoke = (id: string): Promise<RemoteDevices> =>
  call<RemoteDevices>('remote_devices_revoke', { id })

export const remoteSurveyStart = (
  name?: string,
  pointCount?: number,
  outputRoute?: [number, number],
  draftId?: string,
): Promise<RemoteSurveyStatus> =>
  call<RemoteSurveyStatus>('remote_survey_start', { name, pointCount, outputRoute, draftId })

/** Reattach the phone measurement saved for a draft after a desktop restart. */
export const remoteSurveyResume = (draftId: string): Promise<RemoteSurveyResume> =>
  call<RemoteSurveyResume>('remote_survey_resume', { draftId })

/** `resumable`: the draft was kept, so the phone may be offered the measurement again. */
export const remoteSurveyStop = (resumable: boolean): Promise<RemoteSurveyStatus> =>
  call<RemoteSurveyStatus>('remote_survey_stop', { resumable })

export const remoteSurveyStatus = (): Promise<RemoteSurveyStatus> =>
  call<RemoteSurveyStatus>('remote_survey_status')

/** One spot the desktop asks the joined phone to record. */
export interface PhoneCaptureRequest {
  draftId: string
  pointId: string
  channel: 'left' | 'right' | 'both'
  label: string
  outputUid: string
  outputRoute: number[]
  levelDbfs: number
  keepLiveProcessing?: boolean
}

/** Ask the joined phone for one capture; resolves when its upload is stored. */
export const remoteSurveyCapture = (request: PhoneCaptureRequest): Promise<MeasureDone> =>
  call<MeasureDone>('remote_survey_capture', { request })

/** Stop waiting for the phone capture and stop its sweep. */
export const remoteSurveyCaptureCancel = (): Promise<void> =>
  call<void>('remote_survey_capture_cancel')

export type { GlobalEq, HeadphoneCorrection, Profile, ProfileList }

export const eqLibraryList = (): Promise<EqLibraryEntry[]> =>
  call<EqLibraryEntry[]>('eq_library_list')

export const eqLibrarySave = (entry: EqLibraryDraft): Promise<EqLibraryEntry> =>
  call<EqLibraryEntry>('eq_library_save', { entry })

export const eqLibraryRename = (id: string, name: string): Promise<EqLibraryEntry> =>
  call<EqLibraryEntry>('eq_library_rename', { id, name })

export const eqLibraryDelete = (id: string): Promise<void> =>
  call<void>('eq_library_delete', { id })

/** Detect and parse an EQ file for the import sheet. Changes nothing. */
export const eqImportPreview = (text: string, fileName?: string): Promise<EqImport> =>
  call<EqImport>('eq_import_preview', { text, fileName })

export const eqExport = (eq: GlobalEq, format: EqExportFormat): Promise<string> =>
  call<string>('eq_export', { eq, format })

export const eqExportFile = (eq: GlobalEq, format: EqExportFormat, path: string): Promise<void> =>
  call<void>('eq_export_file', { eq, format, path })

export const targetExportFile = (curve: CustomCurve, path: string): Promise<void> =>
  call<void>('target_export_file', { curve, path })
