import { afterEach, describe, expect, it, vi } from 'vitest'
import type { MeasureDone, MeasureStartRequest } from './measureApi'
import { measurementClient } from './measureApi'
import { adaptDesign } from './roomApiAdapt'
import { roomRedesign, verifyPosition } from './roomApi'
import { createDraft } from '@/lib/survey'

const target = {
  preset: 'livingRoomWarm',
  adaptiveSlopeDbPerOct: -0.7,
  fineTune: { bassDb: 0, trebleDb: 0 },
  nightAmount: 0,
  dialogue: false,
} as const

function doneFor(request: MeasureStartRequest, clipped: boolean): MeasureDone {
  const target = request.capture!
  const handle = `${target.surveyId}/${target.pointId}/${target.channel}`
  return {
    jobId: 'verify',
    sampleRate: 48_000,
    takes: [],
    capture: {
      handle,
      surveyId: target.surveyId,
      pointId: target.pointId,
      channel: target.channel,
      label: target.label ?? 'Seat',
      sampleRate: 48_000,
      samples: 48_000,
      peakDb: -3,
      levelDb: -18,
      snrDb: 40,
      rt60S: 0.3,
      directDelayMs: 3,
      clipped,
      driftPpm: null,
      driftWarning: null,
      preview: [],
    },
    driftPpm: null,
    driftSamples: null,
    driftSpanSeconds: null,
    noiseFloorDbfs: -60,
    peakDbfs: -3,
    clipped: false,
    tooQuiet: false,
    warnings: [],
  }
}

async function verificationWithClipped(clipped: ReadonlyArray<string>) {
  const draft = createDraft()
  const design = adaptDesign(await roomRedesign('room-test', target), draft)
  vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) =>
    doneFor(request, clipped.includes(request.capture?.channel ?? '')),
  )
  return (await verifyPosition(draft, design)).verification
}

afterEach(() => vi.restoreAllMocks())

describe('verify clipping report', () => {
  it('reports none only when no check capture clipped', async () => {
    expect((await verificationWithClipped([])).clipping).toBe('none')
  })

  it('counts the check captures that clipped', async () => {
    expect((await verificationWithClipped(['left'])).clipping).toBe('1 capture clipped')
    expect((await verificationWithClipped(['left', 'right'])).clipping).toBe('2 captures clipped')
  })
})
