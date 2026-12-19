import { call, ApiError } from './api'
import type { CustomCurve, Profile } from '@/types'
import type {
  RoomAnalysis,
  RoomAnalyzeInput,
  RoomCurveInfo,
  RoomDesignRequest,
  RoomDesignResult,
  RoomMicSummary,
  RoomPoint,
  RoomSaveInput,
  RoomSaveResult,
  RoomTargetSpec,
} from './roomApiTypes'

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer)
  let binary = ''
  const chunk = 0x8000
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk))
  }
  return btoa(binary)
}

export let lastImportedAnalysis: RoomAnalysis | null = null

/** Import a WAV/REW file. Bytes go to the backend; the browser mock reads the same bytes. */
export async function roomImportIrFile(file: File): Promise<RoomAnalysis> {
  const kind = /\.wav$/i.test(file.name) ? 'wav' : 'rew'
  const bytes = arrayBufferToBase64(await file.arrayBuffer())
  const analysis = await call<RoomAnalysis>('room_import_ir', {
    path: null,
    bytes,
    kind,
    name: file.name,
  })
  lastImportedAnalysis = analysis
  return analysis
}

/** Simulate one of the synthetic shoebox presets. */
export async function roomSimulate(preset: string): Promise<RoomAnalysis> {
  return call<RoomAnalysis>('room_simulate', { preset })
}

export async function roomAnalyzeCaptures(input: RoomAnalyzeInput): Promise<RoomAnalysis> {
  if (input.handles.length === 0) {
    throw new ApiError({
      code: 'room.analyze.empty',
      message: 'No measurement captures were provided.',
    })
  }
  const analysis = await call<RoomAnalysis>('room_analyze_captures', {
    surveyId: input.surveyId,
    handles: input.handles,
    purpose: input.purpose,
  })
  lastImportedAnalysis = analysis
  return analysis
}

/** Design an IIR correction from a cached analysis or explicit magnitude points. */
export async function roomDesign(request: RoomDesignRequest): Promise<RoomDesignResult> {
  return call<RoomDesignResult>('room_design', {
    request: {
      analysisId: request.analysisId ?? null,
      magnitude: request.magnitude ?? null,
      target: request.target,
      caps: request.caps ?? null,
      correctLevel: request.correctLevel ?? false,
      alignArrival: request.alignArrival ?? null,
      roomTarget: request.roomTarget ?? null,
      fitMagnitude: request.fitMagnitude ?? null,
      channelSelection: request.channelSelection ?? null,
    },
  })
}

function dispatchProfilesChanged(): void {
  if (typeof window === 'undefined') return
  window.dispatchEvent(new Event('neutrafi:profiles-changed'))
}

/** Persist the room profile + IR sidecar and create/activate the nf-profile. */
export async function roomSaveProfile(input: RoomSaveInput): Promise<RoomSaveResult> {
  const result = await call<RoomSaveResult>('room_save_profile', {
    request: {
      name: input.name,
      analysis: input.analysis,
      design: input.design,
      mic: input.mic ?? null,
      profileId: input.profileId ?? null,
      activate: input.activate ?? null,
      allowMissingIr: input.allowMissingIr ?? null,
    },
  })
  dispatchProfilesChanged()
  return result
}

/** Write the saved profile's filters as CamillaDSP YAML. */
export async function roomExportCamillaFile(profileId: string, path: string): Promise<void> {
  return call<void>('room_export_camilla', { profileId, path })
}

/** Write the saved profile's filters as a 32-bit float WAV at `sampleRate`. */
export async function roomExportWavFile(
  profileId: string,
  sampleRate: number,
  path: string,
): Promise<void> {
  return call<void>('room_export_wav', { profileId, sampleRate, path })
}

/** Every room target card, add-on and overlay, in display order. */
export async function roomTargetCatalog(): Promise<RoomCurveInfo[]> {
  return call<RoomCurveInfo[]>('room_target_catalog')
}

/** The room target response in dB on 96 log-spaced points from 20 Hz to 20 kHz. */
export async function roomTargetCurve(target: RoomTargetSpec): Promise<RoomPoint[]> {
  return call<RoomPoint[]>('room_target_curve', { roomTarget: target })
}

/** Parse a REW house curve or CSV file into a custom curve, 0 dB at 1 kHz. */
export async function roomTargetParseCurve(text: string): Promise<CustomCurve> {
  return call<CustomCurve>('room_target_parse_curve', { text })
}

/** A custom curve as REW house-curve text. */
export async function roomTargetExportCurve(curve: CustomCurve): Promise<string> {
  return call<string>('room_target_export_curve', { curve })
}

/**
 * Re-design a saved room profile toward another room target from its stored
 * measurements. Nothing is written; the UI shows the result to compare.
 */
export async function roomRedesign(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<RoomDesignResult> {
  return call<RoomDesignResult>('room_redesign', { profileId, roomTarget })
}

/**
 * Re-design toward `roomTarget`, save the new filters into the room and
 * speaker profiles, and apply them when this profile is active.
 */
export async function roomApplyTarget(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<Profile> {
  return call<Profile>('room_apply_target', { profileId, roomTarget })
}

/** Parse a microphone calibration file through nf-room. */
export async function roomMicImport(text: string): Promise<RoomMicSummary> {
  return call<RoomMicSummary>('room_mic_import', { text })
}
