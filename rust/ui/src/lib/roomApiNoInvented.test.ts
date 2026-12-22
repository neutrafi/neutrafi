import { describe, expect, it } from 'vitest'
import { createMockSurveyEngine } from '@/lib/mock'
import { createDraft, surveyReducer } from '@/lib/survey'
import type { Profile } from '@/types'
import { adaptAnalysis, adaptDesign, savedFromResult } from './roomApiAdapt'
import type { RoomAnalysis, RoomDesignResult, RoomSaveResult } from './roomApiTypes'

const EMPTY_DEVIATION = {
  rms20To200Db: 0,
  rms200To10kDb: 0,
  rms100To300Db: 0,
  maxAbsDb: 0,
}

function roomAnalysis(): RoomAnalysis {
  return {
    analysisId: 'analysis-1',
    surveyId: '',
    captures: [],
    kind: 'measured',
    source: 'Test',
    sampleRate: 48_000,
    directDelaySamples: null,
    directDelayMs: null,
    direct: null,
    snrDb: null,
    rt60: null,
    rt60Bands: [],
    magnitude: [
      { hz: 100, db: 1 },
      { hz: 1000, db: 0 },
    ],
    modes: [],
    irAvailable: false,
    notes: [],
  }
}

function designResult(): RoomDesignResult {
  return {
    designId: 'design-1',
    analysisId: 'analysis-1',
    sampleRate: 48_000,
    bands: [],
    preampDb: -1.5,
    measured: [],
    target: [],
    corrected: [],
    correction: [],
    deviationBefore: EMPTY_DEVIATION,
    deviationAfter: EMPTY_DEVIATION,
    caps: {
      maxBoostDb: 6,
      maxCutDb: 12,
      maxBands: 16,
      minHz: 20,
      maxHz: 10_000,
      nullDepthDb: 6,
      nullWidthOctaves: 1 / 6,
      maxQ: 18,
    },
    targetParams: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
    channelDelayMs: { left: 0, right: 0 },
  }
}

describe('no invented room numbers', () => {
  it('leaves missing RT60, latency and coverage null or absent', () => {
    const draft = createDraft()
    const analysis = adaptAnalysis(roomAnalysis(), draft)
    expect(analysis.rt60S).toBeNull()
    expect('coverage' in analysis).toBe(false)
    expect('uncertaintyHighDb' in analysis).toBe(false)

    const design = adaptDesign(designResult(), draft)
    expect(design.latencyMs).toBeNull()
    expect(design.safetyGainDb).toBe(-1.5)

    const saved = savedFromResult(
      {
        profile: { id: 'room-test', name: 'Den' } as Profile,
        roomProfilePath: 'room/room-test/profile.json',
      } as RoomSaveResult,
      draft,
      analysis,
      design,
    )
    // The design predicts a deviation; nothing has measured it yet.
    expect(design.room?.deviationAfter.rms100To300Db).toEqual(expect.any(Number))
    expect(saved.rmsDb).toBeNull()
    expect(saved.rt60S).toBeNull()
    expect(saved.latencyMs).toBeNull()
  })

  it('does not fill a new saved profile with invented values', () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    const saved = surveyReducer(engine.getState(), { type: 'saveProfile' }).savedProfile
    expect(saved).toMatchObject({
      rmsDb: null,
      rt60S: null,
      safetyGainDb: null,
      latencyMs: null,
    })
    engine.dispose()
  })
})
