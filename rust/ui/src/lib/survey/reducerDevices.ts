import type { SurveyDraft, SurveyState } from './types'
import { STEP_INDEX } from './flow'
import { type ActionGroup, type ActionOf, REFINE_OUTPUT_CHANGED, jumpTo } from './reducerShared'

/** Microphone inputs, the output device and the OS permission. */

function devicesLoading(state: SurveyState): SurveyState {
  return { ...state, devicesBusy: true, devicesError: null }
}

/** The stereo pair that stays selected on an output with `channels` channels, else the first. */
function outputPairFor(setup: SurveyDraft['setup'], channels: number): number | undefined {
  const pair = setup.outputPair ?? 0
  const valid = Number.isInteger(pair) && pair >= 0 && pair % 2 === 0 && pair + 1 < channels
  return valid ? setup.outputPair : 0
}

function devicesLoaded(state: SurveyState, action: ActionOf<'devicesLoaded'>): SurveyState {
  const devices = action.devices
  if (devices.length === 0) {
    return {
      ...state,
      inputs: [],
      devicesBusy: false,
      devicesError:
        'No microphone inputs were found. Connect a measurement mic or interface and refresh.',
    }
  }
  const verify = state.verify
  const current = devices.find((device) => device.uid === state.draft.setup.inputUid)
  const selected = current ?? devices.find((device) => device.isDefault) ?? devices[0]
  // Mid-survey, a chosen mic that vanished waits for the person; it is never swapped silently.
  const vanished =
    !current && state.draft.setup.inputUid !== '' && state.stepIndex > STEP_INDEX.setup
  const setup =
    verify
      ? {
          ...state.draft.setup,
          ...(current
            ? {}
            : {
                input: selected.name,
                inputUid: selected.uid,
                sampleRate: Math.round(selected.nominalSampleRate),
                inputChannels: selected.inputChannels,
              }),
        }
      : current || vanished
        ? state.draft.setup
        : {
            ...state.draft.setup,
            input: selected.name,
            inputUid: selected.uid,
            sampleRate: Math.round(selected.nominalSampleRate),
            inputChannels: selected.inputChannels,
          }
  // Mid-survey, a chosen output that vanished (or was replaced) waits for the person too.
  const outputVanished =
    !verify &&
    !state.refine &&
    state.stepIndex > STEP_INDEX.setup &&
    setup.outputUid !== '' &&
    (action.outputUid ?? '') !== setup.outputUid
  const outputName =
    action.outputName ?? devices.find((device) => device.uid === action.outputUid)?.name
  const outputSetup = verify
    ? {
        ...setup,
        ...(setup.outputUid
          ? {}
          : {
              outputUid: action.outputUid || setup.outputUid,
              output:
                action.outputUid
                  ? (outputName ?? (setup.output || 'System output'))
                  : setup.output,
              outputChannels: action.outputChannels ?? setup.outputChannels,
              outputPair: setup.outputPair ?? 0,
            }),
      }
    : outputVanished
      ? setup
      : {
          ...setup,
          outputUid: action.outputUid || setup.outputUid,
          output: action.outputUid
            ? (outputName ?? (setup.output || 'System output'))
            : setup.output,
          outputChannels: action.outputChannels ?? setup.outputChannels,
          outputPair: outputPairFor(setup, action.outputChannels ?? setup.outputChannels ?? 0),
        }
  const loaded: SurveyState = {
    ...state,
    inputs: devices,
    devicesBusy: false,
    permissionBusy: false,
    devicesError: null,
    pendingInput: vanished
      ? { from: state.draft.setup.input, to: selected }
      : current
        ? null
        : state.pendingInput,
    pendingOutput: outputVanished
      ? {
          from: setup.output,
          to: {
            uid: action.outputUid ?? '',
            name: outputName ?? '',
            outputChannels: action.outputChannels ?? 0,
          },
        }
      : (action.outputUid ?? '') === setup.outputUid
        ? null
        : state.pendingOutput,
    permission:
      action.permission ?? (state.permission === 'unknown' ? 'authorized' : state.permission),
    draft: {
      ...state.draft,
      setup: outputSetup,
    },
  }
  // Refine keeps setup and speakers only while the output stays the same.
  const outputChanged =
    state.refine &&
    state.stepIndex > STEP_INDEX.setup &&
    action.outputUid &&
    action.outputUid !== state.draft.setup.outputUid
  if (!outputChanged) return loaded
  return { ...jumpTo(loaded, STEP_INDEX.setup), error: REFINE_OUTPUT_CHANGED }
}

function devicesFailed(state: SurveyState, action: ActionOf<'devicesFailed'>): SurveyState {
  return {
    ...state,
    devicesBusy: false,
    devicesError: action.message,
  }
}

function inputSwapResolved(state: SurveyState): SurveyState {
  return { ...state, pendingInput: null }
}

function outputSwapResolved(state: SurveyState): SurveyState {
  return { ...state, pendingOutput: null }
}

function permissionBusy(state: SurveyState): SurveyState {
  return { ...state, permissionBusy: true, error: null }
}

function permissionLoaded(state: SurveyState, action: ActionOf<'permissionLoaded'>): SurveyState {
  return { ...state, permission: action.status, permissionBusy: false }
}

export const deviceActions: ActionGroup<
  | 'devicesLoading'
  | 'devicesLoaded'
  | 'devicesFailed'
  | 'permissionBusy'
  | 'permissionLoaded'
  | 'inputSwapResolved'
  | 'outputSwapResolved'
> = {
  devicesLoading,
  devicesLoaded,
  devicesFailed,
  inputSwapResolved,
  outputSwapResolved,
  permissionBusy,
  permissionLoaded,
}
