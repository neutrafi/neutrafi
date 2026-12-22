import { buildVerification, createMockSurveyEngine } from '@/lib/mock'
import { describe, expect, it } from 'vitest'
import { applyPhase, seatOutcome, WORSE_RMS_MARGIN_DB } from './applyOutcome'
import type { SavedRoomProfile, SurveyState, VerificationResult } from '@/lib/survey'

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
    expect(applyPhase(baseState({ busy: 'verify', savedProfile }))).toBe('checking')
  })

  it('measures the previous filter while nothing is saved yet', () => {
    expect(applyPhase(baseState({ busy: 'verify' }))).toBe('previous')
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

const outcome = (
  rmsBeforeDb: number,
  rmsAfterDb: number,
  comparedWith: VerificationResult['comparedWith'] = 'uncorrected',
) => ({ rmsBeforeDb, rmsAfterDb, comparedWith })

describe('seatOutcome', () => {
  it('words a verified seat with the distance to the target', () => {
    expect(seatOutcome('verified', outcome(4.6, 1.8))).toMatchObject({
      pill: 'Verified',
      title: '1.8 dB from target at your seat',
    })
  })

  it('says how much closer a marginal result is', () => {
    expect(seatOutcome('marginal', outcome(3.0, 2.4))).toMatchObject({
      pill: 'Marginal',
      title: 'A small improvement',
      body: 'At your seat the result is 0.6 dB closer to the target than without correction. More spots may help.',
    })
    expect(seatOutcome('failed', outcome(3.0, 3.2)).title).toBe('No clear improvement')
  })

  it('says how much further a worse filter is', () => {
    expect(seatOutcome('worse', outcome(2.2, 3.4))).toMatchObject({
      pill: 'Fail',
      title: 'The new filter measured worse',
      body: 'At your seat it is 1.2 dB further from the target than without correction.',
    })
    expect(seatOutcome('worse', outcome(2.2, 3.4, 'previous')).body).toBe(
      'At your seat it is 1.2 dB further from the target than with your previous filter.',
    )
  })
})
