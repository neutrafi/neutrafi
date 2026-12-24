import { ApiError } from '@/lib/api'
import { measureErrorCopy, measureErrorDetail, normalizeMeasureError } from '@/lib/measureApi'
import { captureKey, sweepStopped, type CaptureTaskDeps } from './engineTasks'
import { STEP_INDEX } from './flow'
import {
  channelLabel,
  pointChannelDone,
  pointChannelsComplete,
  replacedDeviceHold,
  requiredChannels,
  suggestedPoint,
} from './selectors'
import type { CaptureSummary, SurveyChannel } from './types'

/** Capture errors that mean the audio device went away mid-survey. */
const DEVICE_GONE_CODES = new Set(['measure.core_audio', 'measure.backend'])

/** Measure the speakers of one spot, the suggested one without a `pointId`. */
export function createCaptureTask(
  deps: CaptureTaskDeps & {
    clearTimer: () => void
    simulateCapture: () => Promise<void>
    updateConvergence: () => Promise<void>
    loadDevices: () => Promise<void>
    watchStop: () => () => boolean
  },
) {
  const { providers, captures, getState, commit } = deps
  const { clearTimer, simulateCapture, updateConvergence, loadDevices, watchStop } = deps
  return (pointId?: string, onlyChannel?: SurveyChannel): Promise<void> => {
    // A second tap would fail as busy and end the display of the sweep that plays.
    if (getState().busy) return Promise.resolve()
    const point = pointId
      ? (getState().draft.points.find((candidate) => candidate.id === pointId) ?? null)
      : suggestedPoint(getState())
    if (!point) return Promise.resolve()
    // A vanished mic pauses measuring until its replacement, file and level are known.
    if (replacedDeviceHold(getState())) return Promise.resolve()
    if (!providers?.capture) {
      return simulateCapture()
    }
    const pending = requiredChannels(getState()).filter(
      (channel) => (!onlyChannel || channel === onlyChannel) && !pointChannelDone(point, channel),
    )
    if (pending.length === 0) return Promise.resolve()
    clearTimer()
    const stopped = watchStop()
    commit({ type: 'beginCapture' })
    commit({ type: 'liveLevel', levelDb: null })
    return (async () => {
      let last: CaptureSummary | undefined
      for (let index = 0; index < pending.length; index += 1) {
        // Between two sweeps nothing plays that a Stop could end.
        if (stopped()) throw sweepStopped()
        const channel = pending[index]
        const base = (index / pending.length) * 100
        const outcome = await providers.capture!(
          getState().draft,
          point,
          channel,
          (levelDb) => commit({ type: 'liveLevel', levelDb }),
          (value) =>
            commit({
              type: 'captureProgress',
              progress: Math.min(99, Math.round(base + (value * 100) / pending.length)),
            }),
        )
        if (!outcome.capture) {
          throw new ApiError({
            code: 'measure.no_signal',
            message: `The ${channelLabel(channel)} sweep finished without a usable capture.`,
          })
        }
        captures.set(captureKey(point.id, channel), outcome.capture)
        last = outcome.summary
        commit({
          type: 'captureChannelDone',
          summary: outcome.summary,
          pointId: point.id,
          channel,
        })
      }
      clearTimer()
      const current = getState().draft.points.find((candidate) => candidate.id === point.id)
      if (!current || !pointChannelsComplete(getState(), current)) {
        commit({ type: 'captureSettled', summary: last })
      } else {
        void updateConvergence()
      }
    })().catch((error: unknown) => {
      clearTimer()
      const apiError = normalizeMeasureError(error)
      commit({
        type: 'captureFailed',
        message: measureErrorCopy(error),
        cancelled: apiError.code === 'measure.cancelled',
        channel: onlyChannel,
        pointId: point.id,
        code: apiError.code,
        detail: measureErrorDetail(error),
      })
      // Re-read the devices so a vanished mic is named and held for confirmation.
      if (DEVICE_GONE_CODES.has(apiError.code)) void loadDevices()
      if (apiError.code === 'measure.permission') {
        // Setup shows Allow microphone and Open System Settings for a revoked permission.
        void loadDevices()
        commit({ type: 'goto', index: STEP_INDEX.setup })
      }
    })
  }
}
