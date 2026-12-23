import { describe, expect, it } from 'vitest'
import { parseMessage } from '../../../../mobile/src/protocol/messages'
import { STEP_INDEX, createDraft, createInitialState, type SurveyState } from '@/lib/survey'
import { applyRemoteView } from '@/pages/calibrate/steps/ApplyStep'
import { listenRemoteView, surveyRemoteView, type RemoteViewSpec } from './remoteView'

function stateAt(step: number, patch: Partial<SurveyState> = {}): SurveyState {
  return { ...createInitialState(createDraft()), status: 'active', stepIndex: step, ...patch }
}

function withCaptured(state: SurveyState, count: number): SurveyState {
  return {
    ...state,
    draft: {
      ...state.draft,
      points: state.draft.points.map((point, index) => ({
        ...point,
        captured: index < count,
      })),
    },
  }
}

function roundTrip(spec: RemoteViewSpec, id: string): void {
  const message = JSON.stringify({
    protocol: 'neutrafi.remote',
    version: 1,
    id,
    type: 'remote_view',
    payload: {
      surveyId: 'srv_1',
      revision: 1,
      view: spec.view,
      actions: spec.actions,
      data: spec.data,
    },
  })
  const parsed = parseMessage(message)
  expect(parsed.type).toBe('remote_view')
  if (parsed.type !== 'remote_view') return
  expect(parsed.payload.view).toBe(spec.view)
  expect(parsed.payload.actions).toEqual(spec.actions)
  expect(parsed.payload.data).toEqual(JSON.parse(JSON.stringify(spec.data)))
}

describe('desktop remote views through the phone parser', () => {
  it('accepts every view kind the desktop publishes', () => {
    const speakersView = surveyRemoteView(stateAt(STEP_INDEX.speakers), null, null)
    const levelsView = surveyRemoteView(stateAt(STEP_INDEX.levels), null, null)
    const areaView = surveyRemoteView(stateAt(STEP_INDEX.area), null, null)
    const measureState = withCaptured(stateAt(STEP_INDEX.measure), 1)
    const next = measureState.draft.points[1]
    const retryState: SurveyState = {
      ...measureState,
      retry: { pointId: next.id, label: next.label, reason: 'moved', attempts: 2 },
    }
    const measureView = surveyRemoteView(measureState, null, null)
    const retryView = surveyRemoteView(retryState, null, null)
    const resultsView = surveyRemoteView(stateAt(STEP_INDEX.results), null, null)
    const targetView = surveyRemoteView(stateAt(STEP_INDEX.target), null, null)
    const strengthView = surveyRemoteView(stateAt(STEP_INDEX.strength), null, null)
    const errorView = surveyRemoteView(
      stateAt(STEP_INDEX.measure, { error: 'Audient iD14 disconnected.' }),
      null,
      null,
    )
    const doneState: SurveyState = { ...stateAt(STEP_INDEX.apply), accepted: true }
    const specs = [
      surveyRemoteView(stateAt(STEP_INDEX.setup), null, null),
      speakersView,
      levelsView,
      areaView,
      measureView,
      retryView,
      resultsView,
      targetView,
      strengthView,
      listenRemoteView({
        side: 'after',
        offsetDb: -1.8,
        trial: null,
        blindActive: false,
        hasRoom: true,
      }),
      listenRemoteView({
        side: 'after',
        offsetDb: null,
        trial: { trialId: 'trial_2', trial: 2, trials: 5, playing: 'x', heardBoth: true },
        blindActive: true,
        hasRoom: true,
      }),
      applyRemoteView(stateAt(STEP_INDEX.apply), 'ready', null, 0),
      applyRemoteView(doneState, 'ready', null, 0),
      errorView,
    ]
    expect(specs.map((spec) => spec?.view)).toEqual([
      'setup_confirm',
      'speakers',
      'levels',
      'area',
      'measure',
      'measure',
      'results',
      'target',
      'strength',
      'listen',
      'listen',
      'apply',
      'done',
      'error',
    ])
    specs.forEach((spec, index) => {
      expect(spec).not.toBeNull()
      roundTrip(spec as RemoteViewSpec, `m-${index + 1}`)
    })
  })

  it('takes a blind answer only after both were played', () => {
    const view = (heardBoth: boolean) =>
      listenRemoteView({
        side: 'after',
        offsetDb: null,
        trial: { trialId: 'trial_1', trial: 1, trials: 5, playing: 'x', heardBoth },
        blindActive: true,
        hasRoom: true,
      })
    expect(view(false)).toMatchObject({
      actions: ['ab_select'],
      data: { body: 'Play X and Y first.' },
    })
    expect(view(true).actions).toEqual(['ab_select', 'blind_answer'])
  })
})
