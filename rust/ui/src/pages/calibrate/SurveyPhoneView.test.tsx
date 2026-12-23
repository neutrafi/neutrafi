import { act, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as api from '@/lib/api'
import * as remote from '@/lib/remoteViewApi'
import { resetMockBackend } from '@/lib/mock'
import { createDraft } from '@/lib/survey'
import { RoomSurvey } from './RoomSurvey'

vi.mock('@/lib/remoteViewApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/remoteViewApi')>()),
  remoteViewPublish: vi.fn().mockResolvedValue(undefined),
  onRemoteAction: vi.fn().mockResolvedValue(() => {}),
}))
// The browser preview has no phone to follow, so the desktop's side is played here.
vi.mock('@/lib/remoteView', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/remoteView')>()),
  remoteFollows: () => true,
}))

function renderAt(step: 'setup' | 'area') {
  const draft = createDraft({ step })
  render(
    <CorrectionProvider enabled onEnabledChange={() => {}}>
      <RoomSurvey
        mode="resume"
        initialDraft={{ ...draft, setup: { ...draft.setup, micSource: 'phone' } }}
        onExit={vi.fn()}
        onComplete={vi.fn()}
      />
    </CorrectionProvider>,
  )
}

it('puts the pairing sheet away once the phone leads', async () => {
  resetMockBackend()
  renderAt('area')
  expect(await screen.findByRole('dialog')).toHaveAccessibleName('Use your phone as the mic')
  act(() => {
    for (const [handler] of vi.mocked(remote.onRemoteAction).mock.calls)
      handler({ surveyId: 's', action: 'choose_area', value: { area: 'seat' } })
  })
  expect(screen.queryByRole('dialog')).toBeNull()
})

it('sends the Setup step to the phone once its survey is open', async () => {
  resetMockBackend()
  const start = api.remoteSurveyStart
  let open = () => {}
  const opened = new Promise<void>((resolve) => {
    open = resolve
  })
  vi.spyOn(api, 'remoteSurveyStart').mockImplementation(async (...args) => {
    await opened
    return start(...args)
  })
  renderAt('setup')
  await waitFor(() => expect(api.remoteSurveyStart).toHaveBeenCalled())
  await act(async () => {})
  // The desktop would drop it now, and it is not sent twice.
  expect(remote.remoteViewPublish).not.toHaveBeenCalled()

  open()
  await waitFor(() =>
    expect(remote.remoteViewPublish).toHaveBeenCalledWith(
      'setup_confirm',
      ['confirm_setup'],
      expect.objectContaining({ title: 'Confirm your setup' }),
    ),
  )
})
