import { afterEach, describe, expect, it, vi } from 'vitest'
import { measurementClient } from './measureApi'
import { adaptDesign } from './roomApiAdapt'
import { roomRedesign, verifyPosition } from './roomApi'
import { createDraft } from '@/lib/survey'
import { doneFor } from '@/test/measureDone'

const target = {
  preset: 'livingRoomWarm',
  adaptiveSlopeDbPerOct: -0.7,
  fineTune: { bassDb: 0, trebleDb: 0 },
  nightAmount: 0,
  dialogue: false,
} as const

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
