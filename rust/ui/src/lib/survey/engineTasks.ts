import { ApiError } from '@/lib/api'
import { measureErrorCopy } from '@/lib/measureApi'
import type { SurveyAction } from './reducer'
import { normalizePermission } from './reducer'
import { capturedPoints, pointChannelDone, requiredChannels } from './selectors'
import type { SurveyCapture, SurveyChannel, SurveyState } from './types'
import type { SurveyProviders } from './engineTypes'

/** Message of a rejected provider call. */
export const providerError = (error: unknown) =>
  error instanceof Error ? error.message : String(error)

/** The error of a sweep that a Stop ended before it played. */
export const sweepStopped = () =>
  new ApiError({ code: 'measure.cancelled', message: 'The measurement was cancelled.' })

/** Key under which one spot's channel capture is kept in memory. */
export const captureKey = (pointId: string, channel: SurveyChannel) => `${pointId}:${channel}`

/** The engine state and actions a capture task reads and changes. */
export interface CaptureTaskDeps {
  providers: SurveyProviders | undefined
  captures: Map<string, SurveyCapture>
  getState: () => SurveyState
  commit: (action: SurveyAction) => void
}

/** Restore the recordings a provider kept on disk for this survey. */
export function createRestoreCaptures(deps: CaptureTaskDeps) {
  const { providers, captures, getState, commit } = deps
  return () => {
    if (!providers?.restore) return
    const surveyId = getState().draft.id
    commit({ type: 'busy', busy: 'capture' })
    void providers
      .restore(getState().draft)
      .then((result) => {
        if (getState().status !== 'active' || getState().draft.id !== surveyId) return
        captures.clear()
        const accepted = result.restored.filter((capture) => {
          const point = getState().draft.points.find((item) => item.id === capture.pointId)
          if (!point || capture.handle !== `${surveyId}/${capture.pointId}/${capture.channel}`) {
            return false
          }
          // The desktop has already picked the newest recording per position, so
          // a phone recording is accepted even when the draft never saved it.
          if (capture.channel === 'both') return true
          return (
            requiredChannels(getState()).includes(capture.channel) &&
            (pointChannelDone(point, capture.channel) || (point.captured && !point.channels))
          )
        })
        for (const capture of accepted)
          captures.set(captureKey(capture.pointId, capture.channel), capture)
        commit({ type: 'restored', captures: accepted, failures: result.failures })
      })
      .catch((error: unknown) => {
        if (getState().status !== 'active' || getState().draft.id !== surveyId) return
        const reason = providerError(error)
        const failures = getState().draft.points.flatMap((point) =>
          requiredChannels(getState())
            .filter(
              (channel) => pointChannelDone(point, channel) || (point.captured && !point.channels),
            )
            .map((channel) => ({ position: point.id, channel, reason })),
        )
        commit({ type: 'restored', captures: [], failures })
      })
  }
}

/** Load the input devices, output and permission into the engine state. */
export function createLoadDevices(deps: CaptureTaskDeps) {
  const { providers, getState, commit } = deps
  return async () => {
    if (!providers?.listInputs && !providers?.permission) return
    commit({ type: 'devicesLoading' })
    commit({ type: 'permissionBusy' })
    try {
      const devices = providers.listInputs ? await providers.listInputs() : getState().inputs
      const permission = providers.permission ? await providers.permission() : null
      const output = providers.defaultOutput
        ? await providers.defaultOutput().catch(() => null)
        : null
      commit({
        type: 'devicesLoaded',
        devices,
        outputUid: output?.uid ?? null,
        outputChannels: output?.outputChannels,
        outputName: output?.name,
        permission: permission
          ? normalizePermission(permission.authorized ? 'authorized' : permission.status)
          : null,
      })
    } catch (error: unknown) {
      commit({ type: 'devicesFailed', message: measureErrorCopy(error) })
      commit({ type: 'permissionLoaded', status: 'unknown' })
    }
  }
}

/** Mic and output swaps the person picks after a vanished device pauses the survey. */
export function createDeviceSwaps(deps: Pick<CaptureTaskDeps, 'getState' | 'commit'>) {
  const { getState, commit } = deps
  return {
    setInput(uid: string) {
      const device = getState().inputs.find((candidate) => candidate.uid === uid)
      if (!device) return
      // Spots at two sample rates cannot be averaged, so the first one sets it.
      const measured = capturedPoints(getState()).length > 0
      commit({
        type: 'setSetup',
        patch: {
          input: device.name,
          inputUid: device.uid,
          ...(measured ? {} : { sampleRate: Math.round(device.nominalSampleRate) }),
          inputChannels: device.inputChannels,
        },
      })
      commit({ type: 'inputSwapResolved' })
    },
    keepInputWaiting() {
      commit({ type: 'inputSwapResolved' })
    },
    confirmOutput() {
      const next = getState().pendingOutput?.to
      if (!next) return
      commit({
        type: 'setSetup',
        patch: {
          output: next.name,
          outputUid: next.uid,
          outputChannels: next.outputChannels,
          outputPair: 0,
          outputSwapped: false,
        },
      })
      commit({ type: 'outputSwapResolved' })
    },
    keepOutputWaiting() {
      commit({ type: 'outputSwapResolved' })
    },
  }
}
