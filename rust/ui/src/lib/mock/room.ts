import type { CustomCurve } from '../../types'
import { ApiError } from '../api'
import type { RoomDesignRequest, RoomSaveInput, RoomTargetSpec } from '../roomApi'
import type { RoomAnalyzeInput } from '../roomApiTypes'
import {
  base64ToBytes,
  browserParseCurve,
  browserRedesign,
  browserTargetCatalog,
  mockApplyTarget,
  mockExportCurve,
  mockMicImport,
  mockRestoreProfile,
  mockSaveProfile,
  mockTargetCurve,
} from './roomMockProfile'
import { mockAnalyzeCaptures, mockImportIr, mockSimulate } from './roomMockAnalysis'
import { browserDesign } from './roomMockDesign'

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
      purpose: args.purpose as RoomAnalyzeInput['purpose'],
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
  room_has_design_input: () => true,
  room_restore_profile: (args) => mockRestoreProfile(String(args.profileId), String(args.version)),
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
