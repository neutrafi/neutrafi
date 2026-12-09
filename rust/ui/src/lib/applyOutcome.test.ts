import { describe, expect, it } from 'vitest'
import { applyPhase, WORSE_RMS_MARGIN_DB } from './applyOutcome'
import {
  buildVerification,
  createMockSurveyEngine,
  type SavedRoomProfile,
  type SurveyState,
} from '@/lib/survey'

function baseState(patch: Partial<SurveyState> = {}): SurveyState {
  const engine = createMockSurveyEngine({ persist: false })
  return { ...engine.getState(), ...patch }
}

const savedProfile: SavedRoomProfile = {
  version: 1,
  name: 'Studio room',
  points: 5,
  activePoints: 5,
  verifiedAt: 0,
  rmsDb: 1.4,
  rt60S: 0.31,
  latencyMs: 2.1,
  safetyGainDb: -4.5,
  stale: false,
  profileId: 'room-new',
}

describe('applyPhase', () => {
  it('is ready before anything is saved', () => {
    expect(applyPhase(baseState())).toBe('ready')
  })

  it('is saving while the save runs', () => {
    expect(applyPhase(baseState({ busy: 'save' }))).toBe('saving')
  })

  it('is checking while the seat sweep runs', () => {
    expect(applyPhase(baseState({ busy: 'verify' }))).toBe('checking')
  })

  it('is checking between the save and the seat sweep', () => {
    expect(applyPhase(baseState({ savedProfile }))).toBe('checking')
  })

  it('is worse when the seat measured higher RMS than before', () => {
    const verification = { ...buildVerification('fail'), rmsBeforeDb: 2.8, rmsAfterDb: 3.4 }
    expect(applyPhase(baseState({ savedProfile, verification }))).toBe('worse')
  })

  it('is not worse when the RMS only reached the margin', () => {
    const verification = {
      ...buildVerification('fail'),
      rmsBeforeDb: 2.8,
      rmsAfterDb: 2.8 + WORSE_RMS_MARGIN_DB,
    }
    expect(applyPhase(baseState({ savedProfile, verification }))).toBe('failed')
  })

  it('maps a pass to verified', () => {
    const verification = buildVerification('pass')
    expect(applyPhase(baseState({ savedProfile, verification }))).toBe('verified')
  })

  it('maps a marginal verdict to marginal', () => {
    const verification = buildVerification('marginal')
    expect(applyPhase(baseState({ savedProfile, verification }))).toBe('marginal')
  })

  it('maps a fail verdict inside the margin to failed', () => {
    const verification = { ...buildVerification('fail'), rmsBeforeDb: 2.8, rmsAfterDb: 2.6 }
    expect(applyPhase(baseState({ savedProfile, verification }))).toBe('failed')
  })

  it('lets the busy state lead while an older result is on screen', () => {
    const verification = buildVerification('pass')
    expect(applyPhase(baseState({ savedProfile, verification, busy: 'verify' }))).toBe('checking')
  })
})
