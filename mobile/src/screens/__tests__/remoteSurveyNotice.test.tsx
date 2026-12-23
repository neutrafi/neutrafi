import { act } from 'react'
import { createRoot } from 'test-renderer'

import type { RemoteView } from '../../protocol/types'
import { RemoteSurveyScreen } from '../RemoteSurveyScreen'

const mockApp = {
  remoteView: null as RemoteView | null,
  remotePosition: null,
  sendRemoteAction: jest.fn(),
  surveyView: 'position',
  captureProgress: 0,
  notice: 'The microphone stopped.' as string | null,
  clearNotice: jest.fn(),
  micBlocked: false,
  leaveSurvey: jest.fn(),
}

jest.mock('../../state/AppState', () => ({ useApp: () => mockApp }))
;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

function show(root: ReturnType<typeof createRoot>, view: RemoteView['view'], revision: number) {
  mockApp.remoteView = { surveyId: 's', revision, view, actions: [], data: { title: 'T' } }
  act(() => root.render(<RemoteSurveyScreen key="screen" />))
}

test('puts a warning away when the survey moves to another step, not before', () => {
  const root = createRoot()
  show(root, 'apply', 1)
  show(root, 'apply', 2)
  expect(mockApp.clearNotice).not.toHaveBeenCalled()
  show(root, 'done', 3)
  expect(mockApp.clearNotice).toHaveBeenCalledTimes(1)
  act(() => root.unmount())
})
