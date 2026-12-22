import {
  getOutputsState,
  routeInUse,
  saveRoute,
  setActiveRoute,
  type OutputsState,
} from './outputsApi'
import type { SoundMove, SurveyChannel, SurveyDraft } from './survey/types'

/** The output channel for a speaker; `swapped` follows the person's channel swap. */
export function outputChannelFor(channel: SurveyChannel, first = 0, swapped = false): number {
  if (channel === 'both') return first
  return first + ((channel === 'right') !== swapped ? 1 : 0)
}

/** The channels, counted from 1, of the measured left and right speaker. */
export function measuredChannels({ setup }: SurveyDraft): [number, number] {
  const channel = (side: 'left' | 'right') =>
    outputChannelFor(side, setup.outputPair ?? 0, setup.outputSwapped) + 1
  return [channel('left'), channel('right')]
}

/** Why a check through live audio would hear other speakers than the measured ones, or null. */
export function otherChannels(draft: SurveyDraft, outputs: OutputsState): string | null {
  if (outputs.activeOutputId !== draft.setup.outputUid) return null
  const route = routeInUse(outputs)
  const [usedLeft, usedRight] = route ? [route.leftChannel, route.rightChannel] : [1, 2]
  const [left, right] = measuredChannels(draft)
  if (usedLeft === left && usedRight === right) return null
  return `Sound plays on channels ${usedLeft} and ${usedRight}, but this room was measured on channels ${left} and ${right}.`
}

/**
 * Play the measured output on two of its channels, with a route it has or a new
 * one. A route that also mixes the sides would do more than was asked for.
 */
async function playOnChannels(
  { setup }: SurveyDraft,
  [leftChannel, rightChannel]: [number, number],
  outputs: OutputsState,
): Promise<void> {
  const match = (state: OutputsState) =>
    state.routes.find(
      (route) =>
        route.deviceId === setup.outputUid &&
        route.leftChannel === leftChannel &&
        route.rightChannel === rightChannel &&
        route.mode === 'stereo',
    )
  const route =
    match(outputs) ??
    match(
      await saveRoute({
        name: `${setup.output} ${leftChannel}-${rightChannel}`,
        deviceId: setup.outputUid,
        leftChannel,
        rightChannel,
        mode: 'stereo',
        trimDb: 0,
        balance: 0,
      }),
    )
  if (route) await setActiveRoute(route.id)
}

/** Move the sound to the measured channels. Null when it needs no move, or plays on another output. */
export async function playOnMeasuredChannels(draft: SurveyDraft): Promise<SoundMove | null> {
  const outputs = await getOutputsState()
  if (!otherChannels(draft, outputs)) return null
  const from = routeInUse(outputs)
  await playOnChannels(draft, measuredChannels(draft), outputs)
  return { from }
}

/**
 * Undo that move and say whether it did. The sound stays where it is when the
 * person moved it somewhere else since then.
 */
export async function playAsBefore(draft: SurveyDraft, { from }: SoundMove): Promise<boolean> {
  const outputs = await getOutputsState()
  if (outputs.activeOutputId !== draft.setup.outputUid || otherChannels(draft, outputs)) {
    return false
  }
  if (from) await setActiveRoute(from.id)
  else await playOnChannels(draft, [1, 2], outputs)
  return true
}
