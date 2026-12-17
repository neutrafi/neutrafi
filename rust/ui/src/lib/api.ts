import { invoke } from '@tauri-apps/api/core'
import type {
  AudioStatus,
  CheckSettings,
  CheckSnapshot,
  CorrectionSettings,
  CorrectionSnapshot,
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
  ResponsePoint,
  TargetParams,
  TargetShape,
  UiState,
} from '../types'
import { mockInvoke } from './mock'
import type { MeasureDone } from './measureApi'

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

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
    if (!isTauri) return await mockInvoke<T>(command, args)
    return await invoke<T>(command, args)
  } catch (error) {
    throw normalizeError(error)
  }
}

/**
 * Invoke a Tauri command directly. Only callers that already checked
 * `isTauri` and provide their own browser fallback should use this.
 */
export async function invokeReal<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args)
  } catch (error) {
    throw normalizeError(error)
  }
}

export const getState = (): Promise<UiState> => call<UiState>('get_state')

export const setSettings = (settings: GlobalEq): Promise<UiState> =>
  call<UiState>('set_settings', { settings })

export const applyApo = (text: string): Promise<UiState> => call<UiState>('apply_apo', { text })

export const exportApo = (): Promise<string> => call<string>('export_apo')

export const reset = (): Promise<UiState> => call<UiState>('reset')

export const previewResponse = (frequencies: number[]): Promise<number[]> =>
  call<number[]>('preview_response', { frequencies })

export const audioStatus = (): Promise<AudioStatus> => call<AudioStatus>('audio_status')

export const startAudio = (): Promise<AudioStatus> => call<AudioStatus>('start_audio')

export const stopAudio = (): Promise<AudioStatus> => call<AudioStatus>('stop_audio')

export const restartAudio = (): Promise<AudioStatus> => call<AudioStatus>('restart_audio')

export const profileList = (): Promise<ProfileList> => call<ProfileList>('profile_list')

export const profileGet = (id: string): Promise<Profile> => call<Profile>('profile_get', { id })

export const profileSave = (profile: Profile): Promise<Profile> =>
  call<Profile>('profile_save', { profile })

export const profileDelete = (id: string): Promise<ProfileList> =>
  call<ProfileList>('profile_delete', { id })

export const profileActivate = (id: string): Promise<Profile> =>
  call<Profile>('profile_activate', { id })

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

export const headphoneImport = (path: string, name: string): Promise<HeadphoneCorrection> =>
  call<HeadphoneCorrection>('headphone_import', { path, name })

export const headphoneImportText = (text: string, name: string): Promise<HeadphoneCorrection> =>
  call<HeadphoneCorrection>('headphone_import_text', { text, name })

export const getCorrection = (): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('get_correction')

export const setCorrection = (settings: CorrectionSettings): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('set_correction', { settings })

export const correctionSetBypass = (bypassed: boolean): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('correction_set_bypass', { bypassed })

export const correctionSetCompareOffset = (offsetDb: number | null): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('correction_set_compare_offset', { offsetDb })

export const correctionCompareOffsetDb = (
  frequenciesHz: number[],
  beforeDb: number[],
  afterDb: number[],
): Promise<number> =>
  call<number>('correction_compare_offset_db', { frequenciesHz, beforeDb, afterDb })

export const correctionApplyProfile = (id: string): Promise<CorrectionSnapshot> =>
  call<CorrectionSnapshot>('correction_apply_profile', { id })

export const checkGet = (): Promise<CheckSnapshot> => call<CheckSnapshot>('check_get')

export const checkSet = (settings: CheckSettings): Promise<CheckSnapshot> =>
  call<CheckSnapshot>('check_set', { settings })

export const checkClear = (): Promise<CheckSnapshot> => call<CheckSnapshot>('check_clear')

export const remoteStatus = (): Promise<RemoteStatus> => call<RemoteStatus>('remote_status')

export const remoteEnable = (remember = false): Promise<RemoteStatus> =>
  call<RemoteStatus>('remote_enable', { remember })

export const remoteDisable = (remember = false): Promise<RemoteStatus> =>
  call<RemoteStatus>('remote_disable', { remember })

export const remotePairingStart = (): Promise<RemotePairing> =>
  call<RemotePairing>('remote_pairing_start')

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

export const remoteSurveyStop = (): Promise<RemoteSurveyStatus> =>
  call<RemoteSurveyStatus>('remote_survey_stop')

export const remoteSurveyStatus = (): Promise<RemoteSurveyStatus> =>
  call<RemoteSurveyStatus>('remote_survey_status')

/** One spot the desktop asks the joined phone to record. */
export interface PhoneCaptureRequest {
  draftId: string
  pointId: string
  channel: 'left' | 'right' | 'both'
  label: string
  outputRoute: number[]
  keepLiveProcessing?: boolean
}

/** Ask the joined phone for one capture; resolves when its upload is stored. */
export const remoteSurveyCapture = (request: PhoneCaptureRequest): Promise<MeasureDone> =>
  call<MeasureDone>('remote_survey_capture', { request })

/** Stop waiting for the phone capture and stop its sweep. */
export const remoteSurveyCaptureCancel = (): Promise<void> =>
  call<void>('remote_survey_capture_cancel')

export type { GlobalEq, HeadphoneCorrection, Profile, ProfileList, ResponsePoint }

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
