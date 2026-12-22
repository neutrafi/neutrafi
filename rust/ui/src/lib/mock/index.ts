import { mockState } from './mockState'
import { responsePoints, suggestedPreamp } from '../eq'
import type { UiState } from '../../types'
import { initialCorrection } from './mockCorrection'

mockState.correction = initialCorrection()

export function state(): UiState {
  return {
    settings: mockState.settings,
    entryId: mockState.eqEntryId,
    suggestedPreampDb: suggestedPreamp(mockState.settings),
    sampleRate: 48000,
    response: responsePoints(mockState.settings),
    stageCount: mockState.settings.parametric.bands.filter((band) => band.enabled).length,
    bandCount: mockState.settings.parametric.bands.length,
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
