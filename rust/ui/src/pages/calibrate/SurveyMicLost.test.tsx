import { act, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { measurementClient } from '@/lib/measureApi'
import { createDraft } from '@/lib/survey'
import type { TrackingNotice } from '@/lib/trackingApi'
import { RoomSurvey } from './RoomSurvey'

// The browser preview does not locate, so the desktop's side is played here.
const desktop = vi.hoisted((): { notify: (notice: TrackingNotice) => void } => ({
  notify: () => {},
}))

vi.mock('@/lib/trackingApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/trackingApi')>()),
  trackingStart: async () => {},
  trackingStop: async () => {},
  onTracking: async (cb: (notice: TrackingNotice) => void) => {
    desktop.notify = cb
    return () => {}
  },
}))
vi.mock('@/lib/remoteView', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/remoteView')>()
  return {
    ...actual,
    liveLocating: (state: Parameters<typeof actual.liveLocating>[0]) =>
      actual.liveLocating(state, true),
  }
})

it('names a wired mic that is unplugged while locating runs', async () => {
  const [mic, other] = await measurementClient.listInputs()
  const draft = createDraft({ step: 'speakers' })
  const output = vi.spyOn(measurementClient, 'defaultOutput')
  render(
    <CorrectionProvider enabled onEnabledChange={() => {}}>
      <RoomSurvey
        mode="resume"
        initialDraft={{
          ...draft,
          setup: {
            ...draft.setup,
            input: mic.name,
            inputUid: mic.uid,
            outputUid: 'out',
            micSource: 'device',
          },
        }}
        onExit={vi.fn()}
        onComplete={vi.fn()}
      />
    </CorrectionProvider>,
  )
  // The list read at the start names every device.
  await waitFor(() => expect(output).toHaveResolved())
  await act(async () => {})
  const gone = `${mic.name} is no longer connected.`
  expect(screen.queryByText(new RegExp(gone))).toBeNull()

  vi.spyOn(measurementClient, 'listInputs').mockResolvedValue([other])
  act(() => desktop.notify({ kind: 'ended', reason: 'the microphone stopped sending sound' }))

  expect(await screen.findByText(new RegExp(gone))).toBeInTheDocument()
})
