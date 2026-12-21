import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import {
  resetMockBackend,
  simulateRemotePhoneJoin,
  simulateRemotePhoneLeave,
  createMockSurveyEngine,
} from '@/lib/mock'
import { liveLocating, wiredMic } from '@/lib/remoteView'
import { STEP_INDEX } from '@/lib/survey'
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
})

describe('followPhone', () => {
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

    expect(followPhone(engine, { phoneConnected: false })).toBe('none-yet')
    expect(followPhone(engine, { phoneConnected: true })).toBe('joined')
    expect(engine.getState().phone).toBe('paired')
    expect(liveLocating(onSpeakers(), true)).toBe(true)
    // Locating stops once measuring is over.
    expect(liveLocating({ ...onSpeakers(), stepIndex: STEP_INDEX.results }, true)).toBe(false)
    // Nothing locates outside the desktop shell.
    expect(liveLocating(onSpeakers(), false)).toBe(false)

    expect(followPhone(engine, { phoneConnected: false })).toBe('left')
    expect(engine.getState().phone).toBe('failed')
    expect(liveLocating(onSpeakers(), true)).toBe(false)
    // Still gone on the next poll; no second pairing sheet.
    expect(followPhone(engine, { phoneConnected: false })).toBe('left')

    expect(followPhone(engine, { phoneConnected: true })).toBe('joined')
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
    expect(wiredMic(wired)).toEqual({
      outputUid: 'out',
      inputUid: 'umik',
      inputChannel: 0,
      sampleRate: setup.sampleRate || 48_000,
    })
    const noInput = { ...wired, draft: { ...wired.draft, setup: { ...setup, inputUid: '' } } }
    expect(liveLocating(noInput, true)).toBe(false)
    expect(wiredMic(noInput)).toBeNull()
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
