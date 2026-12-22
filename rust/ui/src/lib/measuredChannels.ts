import { routeInUse, type OutputsState } from './outputsApi'
import type { SurveyChannel, SurveyDraft } from './survey/types'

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
