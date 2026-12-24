import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import {
  resetMockBackend,
  simulateRemotePhoneJoin,
  simulateRemotePhoneLeave,
  createMockSurveyEngine,
} from '@/lib/mock'
import { clickOutput, liveLocating, wiredMic } from '@/lib/remoteView'
import {
  continueHint,
  createDraft,
  replacedDeviceHold,
  STEP_INDEX,
  type SpeakerCheck,
} from '@/lib/survey'
import { DRAFT_STORAGE_KEY } from '@/lib/survey/storage'
import type { RemoteSurveyStatus } from '@/types'
import { followPhone, usePhoneSurveySession } from './usePhoneSurveySession'

const START = {
  draftId: 'draft-1',
  name: 'Room',
  pointCount: 9,
  outputRoute: [0, 1] as [number, number],
}

describe('usePhoneSurveySession', () => {
  beforeEach(() => resetMockBackend())

  it('starts the survey, reports the phone joining and keeps the survey while inactive', async () => {
    const seen: RemoteSurveyStatus[] = []
    const { rerender, unmount } = renderHook(
      ({ active, finished }) =>
        usePhoneSurveySession(active, finished, START, (status) => seen.push(status)),
      { initialProps: { active: true, finished: false } },
    )
    await waitFor(() => expect(seen.length).toBeGreaterThan(0))
    expect(seen[0]).toMatchObject({ active: true, phoneConnected: false })
    expect((await api.remoteSurveyStatus()).remote.enabled).toBe(true)

    simulateRemotePhoneJoin()
    await waitFor(() => expect(seen.at(-1)?.phoneConnected).toBe(true), { timeout: 2_500 })

    // Stepping back to Setup or closing the pairing sheet leaves it running.
    rerender({ active: false, finished: false })
    expect((await api.remoteSurveyStatus()).active).toBe(true)

    unmount()
    await waitFor(async () => expect((await api.remoteSurveyStatus()).active).toBe(false))
  })

  it('stops a survey that was still starting when the wizard was left', async () => {
    const start = api.remoteSurveyStart
    let release = () => {}
    const gate = new Promise<void>((resolve) => (release = resolve))
    const spy = vi.spyOn(api, 'remoteSurveyStart').mockImplementation(async (...args) => {
      const status = await start(...args)
      await gate
      return status
    })
    const { unmount } = renderHook(() => usePhoneSurveySession(true, false, START, vi.fn()))
    await waitFor(async () => expect((await api.remoteSurveyStatus()).active).toBe(true))
    unmount()
    release()
    await waitFor(async () => expect((await api.remoteSurveyStatus()).active).toBe(false))
    spy.mockRestore()
  })

  it('stops the survey when the wizard finishes', async () => {
    const onStatus = vi.fn()
    const { rerender } = renderHook(
      ({ finished }) => usePhoneSurveySession(!finished, finished, START, onStatus),
      { initialProps: { finished: false } },
    )
    await waitFor(() => expect(onStatus).toHaveBeenCalled())
    rerender({ finished: true })
    await waitFor(async () => expect((await api.remoteSurveyStatus()).active).toBe(false))
  })

  it('lets the phone come back only to a kept draft', async () => {
    const stop = vi.spyOn(api, 'remoteSurveyStop')
    const leave = async () => {
      const onStatus = vi.fn()
      const { unmount } = renderHook(() => usePhoneSurveySession(true, false, START, onStatus))
      await waitFor(() => expect(onStatus).toHaveBeenCalled())
      unmount()
    }
    await leave()
    expect(stop).toHaveBeenLastCalledWith(false)

    await waitFor(async () => expect((await api.remoteSurveyStatus()).active).toBe(false))
    localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify({ id: START.draftId }))
    await leave()
    expect(stop).toHaveBeenLastCalledWith(true)
    localStorage.removeItem(DRAFT_STORAGE_KEY)
    stop.mockRestore()
  })
})

/** The survey's status with these phones connected. */
const status = (phoneConnected: boolean, ...connectedDeviceIds: string[]) => ({
  phoneConnected,
  remote: { connectedDeviceIds },
})

describe('followPhone', () => {
  it('asks for the file and a new level check when another phone takes over', () => {
    const draft = createDraft()
    const setup = { ...draft.setup, micSource: 'phone' as const }
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: { ...draft, setup, step: 'levels', speakerCheck: 'found' },
    })
    engine.resumeSurvey()
    // The level was accepted before the phone gave its id.
    engine.setLevelState('good')
    followPhone(engine, status(true, 'phone-a'))
    engine.next()
    expect(engine.getState().stepIndex).toBe(STEP_INDEX.area)
    engine.next()
    expect(replacedDeviceHold(engine.getState())).toBeNull()
    // The same phone after a lost connection, also beside a second one.
    followPhone(engine, status(false))
    followPhone(engine, status(true, 'phone-a'))
    followPhone(engine, status(true, 'phone-b', 'phone-a'))
    expect(replacedDeviceHold(engine.getState())).toBeNull()

    followPhone(engine, status(true, 'phone-b'))
    expect(replacedDeviceHold(engine.getState())).toBe(
      'Choose the calibration file of the new microphone first.',
    )
    engine.setSetup({ flatMicFor: 'phone:phone-b' })
    expect(replacedDeviceHold(engine.getState())).toBe(
      'Check the level of the new microphone first.',
    )
    engine.goToStep(STEP_INDEX.levels)
    expect(continueHint(engine.getState())).toBe('Get a good level before continuing.')
    engine.setLevelState('good')
    engine.next()
    expect(replacedDeviceHold(engine.getState())).toBeNull()
  })

  it('turns live locating on when the phone joins and off when it leaves', async () => {
    const engine = createMockSurveyEngine()
    engine.startSurvey()
    // A phone-mic wizard on Find your speakers, with the engine's phone state.
    const onSpeakers = () => {
      const state = engine.getState()
      const setup = { ...state.draft.setup, micSource: 'phone' as const }
      return { ...state, stepIndex: STEP_INDEX.speakers, draft: { ...state.draft, setup } }
    }
    expect(liveLocating(onSpeakers(), true)).toBe(false)

    expect(followPhone(engine, status(false))).toBe('none-yet')
    expect(followPhone(engine, status(true))).toBe('joined')
    expect(engine.getState().phone).toBe('paired')
    expect(liveLocating(onSpeakers(), true)).toBe(true)
    // Locating stops once measuring is over.
    expect(liveLocating({ ...onSpeakers(), stepIndex: STEP_INDEX.results }, true)).toBe(false)
    // Nothing locates outside the desktop shell.
    expect(liveLocating(onSpeakers(), false)).toBe(false)

    expect(followPhone(engine, status(false))).toBe('left')
    expect(engine.getState().phone).toBe('failed')
    expect(liveLocating(onSpeakers(), true)).toBe(false)
    // Still gone on the next poll; no second pairing sheet.
    expect(followPhone(engine, status(false))).toBe('left')

    expect(followPhone(engine, status(true))).toBe('joined')
    expect(liveLocating(onSpeakers(), true)).toBe(true)
  })

  it('turns live locating on for a wired mic on this computer', () => {
    const engine = createMockSurveyEngine()
    engine.startSurvey()
    const state = engine.getState()
    const setup = {
      ...state.draft.setup,
      micSource: 'device' as const,
      inputUid: 'umik',
      outputUid: 'out',
    }
    const wired = { ...state, stepIndex: STEP_INDEX.speakers, draft: { ...state.draft, setup } }
    expect(liveLocating(wired, true)).toBe(true)
    expect(clickOutput(wired)).toEqual({ outputUid: 'out', outputPair: 0, levelDbfs: -20 })
    expect(wiredMic(wired)).toEqual({
      inputUid: 'umik',
      inputChannel: 0,
      sampleRate: setup.sampleRate || 48_000,
    })
    const noInput = { ...wired, draft: { ...wired.draft, setup: { ...setup, inputUid: '' } } }
    expect(liveLocating(noInput, true)).toBe(false)
    expect(wiredMic(noInput)).toBeNull()

    // Gone on without a located speaker, the clicks would play for nothing.
    const measuring = (speakerCheck: SpeakerCheck) => ({
      ...wired,
      stepIndex: STEP_INDEX.measure,
      draft: { ...wired.draft, speakerCheck },
    })
    expect(liveLocating(measuring('found'), true)).toBe(true)
    expect(liveLocating(measuring('skipped'), true)).toBe(false)
  })

  it('reports a phone that drops in the browser mock', async () => {
    await api.remoteEnable()
    await api.remoteSurveyStart('Room', 9, [0, 1], 'draft-1')
    simulateRemotePhoneJoin()
    expect((await api.remoteSurveyStatus()).phoneConnected).toBe(true)
    simulateRemotePhoneLeave()
    expect((await api.remoteSurveyStatus()).phoneConnected).toBe(false)
  })
})
