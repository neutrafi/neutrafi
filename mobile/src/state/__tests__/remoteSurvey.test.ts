import type { PositionUpdate, RemoteView } from '../../protocol/types';
import {
  initialRemoteSurvey,
  remoteSurveyReducer,
  type RemoteSurveyState,
} from '../remoteSurvey';

const view = (over: Partial<RemoteView> = {}): RemoteView => ({
  surveyId: 'srv_1',
  revision: 1,
  view: 'measure',
  actions: ['skip'],
  data: { title: 'Measure' },
  ...over,
});

const position = (over: Partial<PositionUpdate> = {}): PositionUpdate => ({
  surveyId: 'srv_1',
  xM: 3,
  yM: 2.5,
  uncertaintyM: 0.08,
  tracking: 'ok',
  still: false,
  ...over,
});

const reduce = (events: Parameters<typeof remoteSurveyReducer>[1][]): RemoteSurveyState =>
  events.reduce(remoteSurveyReducer, initialRemoteSurvey);

describe('remote survey view state', () => {
  test('a newer revision replaces the current view', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 1 }) },
      { type: 'view', view: view({ revision: 2, data: { title: 'Measure again' } }) },
    ]);
    expect(state.view?.revision).toBe(2);
    expect(state.view?.data.title).toBe('Measure again');
    expect(state.surveyId).toBe('srv_1');
  });

  test('an older revision never replaces the current view', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 5 }) },
      { type: 'view', view: view({ revision: 4 }) },
    ]);
    expect(state.view?.revision).toBe(5);
  });

  test('views for another survey are ignored', () => {
    const state = reduce([
      { type: 'view', view: view({ surveyId: 'srv_1', revision: 1 }) },
      { type: 'view', view: view({ surveyId: 'srv_2', revision: 9 }) },
      { type: 'position', position: position({ surveyId: 'srv_2' }) },
    ]);
    expect(state.surveyId).toBe('srv_1');
    expect(state.view?.surveyId).toBe('srv_1');
    expect(state.position).toBeNull();
  });

  test('the latest position dot is kept', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 1 }) },
      { type: 'position', position: position({ xM: 3.1 }) },
      { type: 'position', position: position({ xM: 3.2, still: true }) },
    ]);
    expect(state.position?.xM).toBe(3.2);
    expect(state.position?.still).toBe(true);
  });

  test('leaving the survey clears the view and the dot', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 1 }) },
      { type: 'position', position: position() },
      { type: 'leave' },
    ]);
    expect(state).toEqual(initialRemoteSurvey);
  });
});
