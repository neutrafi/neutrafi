import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from './api'
import { measurementClient } from './measureApi'
import { resetMockBackend, simulateRemotePhoneJoin } from './mock'
import { cancelSurveyCapture, capturePosition, verifyPosition } from './roomApi'
import { createDraft, type CorrectionDesign, type SurveyDraft } from './survey'
import * as refineDiscard from './survey/refineDiscard'

function draftFor(micSource: 'phone' | 'device'): SurveyDraft {
  const draft = createDraft()
  return {
    ...draft,
    setup: { ...draft.setup, micSource, outputPair: 2, outputSwapped: true },
  }
}

async function joinedPhone(): Promise<void> {
  await api.remoteEnable()
  await api.remoteSurveyStart('Room', 9, [2, 3], 'draft')
  simulateRemotePhoneJoin()
}

describe('capture routing', () => {
  beforeEach(() => resetMockBackend())
  afterEach(() => vi.restoreAllMocks())

  it('sends a phone-mic capture to the phone and never to the wired client', async () => {
    await joinedPhone()
    const phone = vi.spyOn(api, 'remoteSurveyCapture')
    const wired = vi.spyOn(measurementClient, 'capture')
    const draft = draftFor('phone')
    const point = draft.points[0]

    const outcome = await capturePosition(draft, point, 'left')
    // The swap moves the left speaker to the pair's second channel.
    expect(phone).toHaveBeenCalledWith(
      expect.objectContaining({
        draftId: draft.id,
        pointId: point.id,
        channel: 'left',
        outputRoute: [3],
        keepLiveProcessing: false,
      }),
    )
    expect(outcome.capture?.handle).toBe(`${draft.id}/${point.id}/left`)

    await capturePosition(draft, point, 'both')
    expect(phone).toHaveBeenLastCalledWith(
      expect.objectContaining({ channel: 'both', outputRoute: [2, 3] }),
    )
    expect(wired).not.toHaveBeenCalled()
  })

  it('plays on the output of the survey at the level that was checked', async () => {
    await joinedPhone()
    const phone = vi.spyOn(api, 'remoteSurveyCapture')
    const draft = draftFor('phone')
    // The phone clipped twice, so the level check settled on a quieter sound.
    draft.setup = { ...draft.setup, outputUid: 'survey-output', testLevelDbfs: -32 }
    await capturePosition(draft, draft.points[0], 'left')
    await capturePosition(draft, draft.points[0], 'both', undefined, undefined, true)
    for (const [request] of phone.mock.calls) {
      expect(request).toMatchObject({ outputUid: 'survey-output', levelDbfs: -32 })
    }
    expect(phone).toHaveBeenCalled()
  })

  it('refuses a phone take whose bass is lost in the room noise', async () => {
    await joinedPhone()
    const heard = api.remoteSurveyCapture
    vi.spyOn(api, 'remoteSurveyCapture').mockImplementation(async (request) => {
      const done = await heard(request)
      return { ...done, bandSnr: { ...done.bandSnr!, lowDb: 3, passes: false, bassFails: true } }
    })
    const draft = draftFor('phone')
    await expect(capturePosition(draft, draft.points[0], 'left')).rejects.toMatchObject({
      code: 'measure.too_noisy',
    })
  })

  it('records the first spot twice and refuses a phone that changes the sound', async () => {
    await joinedPhone()
    const heard = api.remoteSurveyCapture
    const phone = vi.spyOn(api, 'remoteSurveyCapture')
    const release = vi.spyOn(refineDiscard, 'releaseRecordings')
    const draft = draftFor('phone')
    const [seat, next] = draft.points
    const progress = vi.fn()
    await capturePosition(draft, seat, 'left', undefined, progress)
    expect(phone).toHaveBeenCalledTimes(2)

    const points = [{ ...seat, captured: true, mic: 'phone' }, next]
    phone.mockClear()
    await capturePosition({ ...draft, points }, next, 'left')
    expect(phone).toHaveBeenCalledTimes(1)
    expect(release).not.toHaveBeenCalled()

    // Automatic gain turned the second sweep up by 4 dB.
    let sweeps = 0
    phone.mockImplementation(async (request) => {
      const done = await heard(request)
      const louder = (sweeps++ % 2) * 4
      return { ...done, capture: { ...done.capture!, levelDb: -20 + louder } }
    })
    await expect(capturePosition(draft, seat, 'left')).rejects.toMatchObject({
      code: 'measure.takes_disagree',
    })
    expect(release).toHaveBeenCalledTimes(1)
  })

  it('keeps nothing of the first spot when its second sweep fails', async () => {
    await joinedPhone()
    const heard = api.remoteSurveyCapture
    const release = vi.spyOn(refineDiscard, 'releaseRecordings')
    let sweeps = 0
    vi.spyOn(api, 'remoteSurveyCapture').mockImplementation((request) =>
      sweeps++ === 0 ? heard(request) : Promise.reject(new Error('The phone left.')),
    )
    const draft = draftFor('phone')
    const seat = draft.points[0]
    await expect(capturePosition(draft, seat, 'left')).rejects.toThrow('The phone left.')
    expect(release).toHaveBeenCalledWith(draft.id, [`${draft.id}/${seat.id}/left`])
  })

  it('stops between the two sweeps of the first spot', async () => {
    await joinedPhone()
    const heard = api.remoteSurveyCapture
    const draft = draftFor('phone')
    const phone = vi.spyOn(api, 'remoteSurveyCapture').mockImplementation(async (request) => {
      const done = await heard(request)
      await cancelSurveyCapture(draft)
      return done
    })
    await expect(capturePosition(draft, draft.points[0], 'left')).rejects.toMatchObject({
      code: 'measure.cancelled',
    })
    expect(phone).toHaveBeenCalledTimes(1)
  })

  it('sends a phone-mic verification to the phone with the correction kept on', async () => {
    await joinedPhone()
    const phone = vi.spyOn(api, 'remoteSurveyCapture')
    const wired = vi.spyOn(measurementClient, 'capture')
    const draft = draftFor('phone')
    const design = {
      latencyMs: 0,
      room: {
        target: [],
        deviationBefore: { rms100To300Db: 3, rms200To10kDb: 3 },
        deviationAfter: { rms100To300Db: 2, rms200To10kDb: 2 },
      },
    } as unknown as CorrectionDesign

    // Only the requests matter here; the mock analysis may not fit this design.
    await verifyPosition(draft, design).catch(() => undefined)
    expect(phone).toHaveBeenCalledWith(
      expect.objectContaining({
        pointId: `${draft.points[0].id}-verify`,
        // As music does: the route in use sends it to the measured channels.
        outputRoute: [0],
        keepLiveProcessing: true,
      }),
    )
    expect(wired).not.toHaveBeenCalled()
  })

  it('fails a phone capture when no phone has joined', async () => {
    await api.remoteEnable()
    await api.remoteSurveyStart('Room', 9, [2, 3], 'draft')
    const draft = draftFor('phone')
    await expect(capturePosition(draft, draft.points[0], 'left')).rejects.toMatchObject({
      code: 'remote.capture.no_phone',
    })
  })

  it('keeps wired captures on the wired client', async () => {
    const phone = vi.spyOn(api, 'remoteSurveyCapture')
    const wired = vi.spyOn(measurementClient, 'capture')
    const draft = draftFor('device')

    await capturePosition(draft, draft.points[0], 'left')
    expect(wired).toHaveBeenCalledWith(
      expect.objectContaining({ outputChannel: 3, keepLiveProcessing: false }),
      expect.anything(),
    )
    await capturePosition(draft, draft.points[0], 'right', undefined, undefined, true)
    expect(wired).toHaveBeenLastCalledWith(
      expect.objectContaining({ outputChannel: 1, keepLiveProcessing: true }),
      expect.anything(),
    )
    expect(phone).not.toHaveBeenCalled()
  })

  it('cancels on the mic that records, and the sound this computer plays', async () => {
    const phoneCancel = vi.spyOn(api, 'remoteSurveyCaptureCancel')
    const wiredCancel = vi.spyOn(measurementClient, 'cancel')

    await cancelSurveyCapture(draftFor('phone'))
    expect(phoneCancel).toHaveBeenCalledTimes(1)
    expect(wiredCancel).toHaveBeenCalledTimes(1)

    await cancelSurveyCapture(draftFor('device'))
    expect(wiredCancel).toHaveBeenCalledTimes(2)
    expect(phoneCancel).toHaveBeenCalledTimes(1)
  })
})
