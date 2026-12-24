import { mockState } from './mockState'
import { responseCurves, suggestedPreamp } from '../eq'
import type { UiState } from '../../types'
import { initialCorrection } from './mockCorrection'
import { soundOf } from './sounds'

mockState.correction = initialCorrection()

/** The EQ of an output, or with null of the one that plays. */
export function state(output: string | null = null): UiState {
  const { eq, eqEntry } = soundOf(output ?? mockState.playing)
  return {
    output: output ?? mockState.playing,
    settings: eq,
    entryId: eqEntry,
    suggestedPreampDb: suggestedPreamp(eq),
    sampleRate: 48000,
    ...responseCurves(eq),
    stageCount: eq.parametric.bands.filter((band) => band.enabled).length,
    bandCount: eq.parametric.bands.length,
    graphicBandCount: 10,
  }
}

export function mockError(code: string, message: string, line?: number): never {
  throw { code, message, ...(line === undefined ? {} : { line }) }
}

export { mockCommandNames, mockInvoke } from './mockCommands'
export { mockListen } from './mockEvents'
export {
  simulateRemoteLinkExpired,
  simulateRemotePhoneCode,
  simulateRemotePhoneJoin,
  simulateRemotePhoneLeave,
  simulateRemotePhoneReconnect,
  simulateRemotePhoneRejected,
} from './mockRemote'
export {
  mockSetConfigProblem,
  mockSetLaunchAtLoginError,
  mockSetRemoteError,
  mockSetShortcutError,
} from './mockConfig'
export { mockSetCorrectionFault, resetMockBackend } from './mockCorrection'
export { mockWriteProfileFile } from './mockProfiles'
export { resetHostMock } from './host'
export { resetAppsMock, RUNNING_APPS } from './apps'
export { resetOutputsMock } from './outputs'
export { MOCK_INPUT_DEVICES, setMockLevelScenario } from './measure'
export { saveMockCapture } from './capture'
export {
  buildAnalysis,
  buildDesign,
  buildVerification,
  mockRoomCurve,
  mockSpotCurves,
} from './curves'
export { createMockSurveyEngine } from './engine'
export { LEVEL_READINGS } from './levels'
