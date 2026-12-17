import { makeMessage, parseMessage } from '../../protocol/messages'
import type { RemoteAction } from '../../protocol/types'
import {
  abSelect,
  apply,
  blindAnswer,
  chooseArea,
  confirmSetup,
  continueStep,
  fineTune,
  keepPrevious,
  pickTarget,
  removeSpot,
  retry,
  setAddon,
  setStrength,
  skip,
  startCapture,
  stopHere,
  type RemoteViewRef,
} from '../remoteActions'

const view: RemoteViewRef = { surveyId: 'srv_1', revision: 3 }

/** Every built payload must satisfy the protocol's own `remote_action` check. */
function expectValid(action: RemoteAction): RemoteAction {
  const parsed = parseMessage(makeMessage('m-1', 'remote_action', action))
  expect(parsed.type).toBe('remote_action')
  return action
}

describe('remote_action payload builders', () => {
  test('confirm_setup, start_capture, retry, skip, stop_here, continue, keep_previous and apply carry no value', () => {
    for (const action of [
      confirmSetup(view),
      startCapture(view),
      retry(view),
      skip(view),
      stopHere(view),
      continueStep(view),
      keepPrevious(view),
      apply(view),
    ]) {
      expectValid(action)
      expect(action).not.toHaveProperty('value')
      expect(action.surveyId).toBe('srv_1')
      expect(action.revision).toBe(3)
    }
  })

  test('choose_area carries the listening area', () => {
    expect(expectValid(chooseArea(view, 'seat'))).toEqual({
      surveyId: 'srv_1',
      revision: 3,
      action: 'choose_area',
      value: { area: 'seat' },
    })
    expect(expectValid(chooseArea(view, 'sofa')).value).toEqual({ area: 'sofa' })
  })

  test('remove_spot carries the point id', () => {
    expect(expectValid(removeSpot(view, 'pt_004')).value).toEqual({ pointId: 'pt_004' })
  })

  test('pick_target carries the target id', () => {
    expect(expectValid(pickTarget(view, 'living_room_warm')).value).toEqual({
      targetId: 'living_room_warm',
    })
  })

  test('fine_tune carries both bands', () => {
    expect(expectValid(fineTune(view, -6, 6)).value).toEqual({ bassDb: -6, trebleDb: 6 })
  })

  test('set_addon carries the add-on and its switch', () => {
    expect(expectValid(setAddon(view, 'night', true)).value).toEqual({
      addon: 'night',
      enabled: true,
    })
    expect(expectValid(setAddon(view, 'dialogue', false)).value).toEqual({
      addon: 'dialogue',
      enabled: false,
    })
  })

  test('set_strength carries the strength', () => {
    expect(expectValid(setStrength(view, 'gentle')).value).toEqual({ strength: 'gentle' })
    expect(expectValid(setStrength(view, 'normal')).value).toEqual({ strength: 'normal' })
    expect(expectValid(setStrength(view, 'strong')).value).toEqual({ strength: 'strong' })
  })

  test('ab_select carries the side', () => {
    expect(expectValid(abSelect(view, 'a')).value).toEqual({ side: 'a' })
    expect(expectValid(abSelect(view, 'b')).value).toEqual({ side: 'b' })
  })

  test('blind_answer carries the trial and the answer', () => {
    expect(expectValid(blindAnswer(view, 'trial_2', 'x')).value).toEqual({
      trialId: 'trial_2',
      answer: 'x',
    })
    expect(expectValid(blindAnswer(view, 'trial_2', 'y')).value).toEqual({
      trialId: 'trial_2',
      answer: 'y',
    })
  })
})
