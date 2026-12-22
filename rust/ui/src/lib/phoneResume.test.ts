import { beforeEach, describe, expect, it } from 'vitest'
import * as api from '@/lib/api'
import {
  resetMockBackend,
  simulateRemoteLinkExpired,
  simulateRemotePhoneRejected,
  simulateRemotePhoneReconnect,
} from '@/lib/mock'
import { phoneResumeNotice, resumeErrorNotice } from '@/lib/phoneResume'
import type { RemoteSurveyStatus } from '@/types'

function statusWith(
  survey: Partial<NonNullable<RemoteSurveyStatus['survey']>>,
): RemoteSurveyStatus {
  return {
    active: true,
    survey: {
      surveyId: 'srv_test',
      name: 'Room',
      pointIndex: 2,
      pointCount: 9,
      phoneJoined: false,
      completed: false,
      startedAtMs: 0,
      sweep: {
        startHz: 20,
        endHz: 20000,
        durationS: 4,
        fadeS: 0.01,
        sampleRateHz: 48000,
        tailMs: 1000,
      },
      points: [],
      captures: [],
      resumed: true,
      joinRejection: null,
      ...survey,
    },
    remote: { enabled: true, running: true, desktopName: 'Studio Mac', mdns: false },
  } as RemoteSurveyStatus
}

describe('phoneResumeNotice', () => {
  it('says the phone reconnected and where it continues', () => {
    expect(phoneResumeNotice(statusWith({ phoneJoined: true, pointIndex: 4 }))).toEqual({
      tone: 'live',
      text: 'Phone reconnected — continuing at position 4',
    })
  })

  it('waits for the phone while the survey is resumed but not joined', () => {
    expect(phoneResumeNotice(statusWith({ phoneJoined: false }))?.tone).toBe('waiting')
  })

  it('offers a redo when every position is already stored', () => {
    expect(phoneResumeNotice(statusWith({ completed: true }))?.text).toBe(
      'Every position is stored on this desktop. To redo one, join again on your phone.',
    )
    expect(phoneResumeNotice(statusWith({ completed: true, phoneJoined: true }))?.text).toBe(
      'Phone reconnected. Every position is stored on this desktop.',
    )
  })

  it('shows the rejection reason when the desktop refused the phone', () => {
    expect(
      phoneResumeNotice(
        statusWith({ joinRejection: 'This phone is not paired with the resumed survey.' }),
      ),
    ).toEqual({
      tone: 'warning',
      text: 'Phone not reconnected. This phone is not paired with the resumed survey.',
    })
  })

  it('is silent for surveys that were not resumed', () => {
    expect(phoneResumeNotice(statusWith({ resumed: false }))).toBeNull()
    expect(
      phoneResumeNotice({
        active: false,
        remote: { enabled: false, running: false, desktopName: '', mdns: false },
      } as RemoteSurveyStatus),
    ).toBeNull()
  })
})

describe('resumeErrorNotice', () => {
  it('stays quiet for a draft that never had a phone', () => {
    expect(resumeErrorNotice({ code: 'remote.survey.link_unknown', message: 'none' })).toBeNull()
  })

  it('shows an expired pairing with its reason', () => {
    expect(
      resumeErrorNotice({
        code: 'remote.survey.link_expired',
        message: 'This survey expired after 30 days.',
      }),
    ).toEqual({
      tone: 'warning',
      text: 'Phone not reconnected. This survey expired after 30 days.',
    })
  })

  it('reads plain Error objects too', () => {
    expect(resumeErrorNotice(new Error('Turn on Remote to reconnect your phone.'))?.text).toBe(
      'Phone not reconnected. Turn on Remote to reconnect your phone.',
    )
  })
})

describe('mock backend resume', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('reattaches a saved survey and follows the phone reconnect', async () => {
    await api.remoteEnable()
    await api.remoteSurveyStart('Living room', 9, undefined, 'draft-resume')
    await api.remoteSurveyStop()

    const resumed = await api.remoteSurveyResume('draft-resume')
    expect(resumed.restoredPositions).toBe(1)
    expect(resumed.status.survey?.resumed).toBe(true)
    expect(resumed.status.survey?.pointIndex).toBe(2)
    expect(phoneResumeNotice(resumed.status)?.tone).toBe('waiting')

    simulateRemotePhoneReconnect()
    const reconnected = await api.remoteSurveyStatus()
    expect(phoneResumeNotice(reconnected)?.text).toBe(
      'Phone reconnected — continuing at position 2',
    )
  })

  it('reports a rejected phone with the desktop reason', async () => {
    await api.remoteEnable()
    await api.remoteSurveyStart('Living room', 9, undefined, 'draft-reject')
    await api.remoteSurveyStop()
    await api.remoteSurveyResume('draft-reject')
    simulateRemotePhoneRejected('This phone is not paired with the resumed survey.')
    const status = await api.remoteSurveyStatus()
    expect(phoneResumeNotice(status)?.text).toContain('not paired')
  })

  it('refuses an expired pairing before anything is restored', async () => {
    await api.remoteEnable()
    await api.remoteSurveyStart('Living room', 9, undefined, 'draft-old')
    await api.remoteSurveyStop()
    simulateRemoteLinkExpired(true)
    const error = await api.remoteSurveyResume('draft-old').catch((caught: unknown) => caught)
    expect(resumeErrorNotice(error)?.text).toContain('expired')
    expect((await api.remoteSurveyStatus()).active).toBe(false)
  })

  it('does not invent a link for a draft that never used a phone', async () => {
    await api.remoteEnable()
    const error = await api.remoteSurveyResume('never-paired').catch((caught: unknown) => caught)
    expect(resumeErrorNotice(error)).toBeNull()
  })
})
