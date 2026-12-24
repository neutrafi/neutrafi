import { makePoints } from './draft'
import type { SurveyState } from './types'
import { capturedPoints } from './selectors'
import { type ActionGroup, type ActionOf, withDraft } from './reducerShared'
import { keptLevel, withSetup } from './surveyMic'

/** Area, speakers, mic and test level: everything before the first spot. */
function setArea(state: SurveyState, action: ActionOf<'setArea'>): SurveyState {
  // A new layout would orphan recordings, so the area is fixed once a spot is captured.
  if (state.busy || capturedPoints(state).length > 0 || state.draft.area === action.area) {
    return state
  }
  return withDraft(
    { ...state, analysis: null, design: null, verification: null },
    { ...state.draft, area: action.area, points: makePoints(action.area) },
  )
}

function setSetup(state: SurveyState, action: ActionOf<'setSetup'>): SurveyState {
  const { name, seat, ...setup } = action.patch
  const draft = {
    ...state.draft,
    name: name ?? state.draft.name,
    seat: seat ?? state.draft.seat,
  }
  const next = { ...state.draft.setup, ...setup }
  // A phone takes over from a mic that vanished, so nothing waits for its replacement.
  const pendingInput = next.micSource === 'phone' ? null : state.pendingInput
  return withDraft({ ...state, ...keptLevel(state, next), pendingInput }, withSetup(draft, next))
}

function swapOutputChannels(state: SurveyState): SurveyState {
  return withDraft(state, {
    ...state.draft,
    setup: { ...state.draft.setup, outputSwapped: !state.draft.setup.outputSwapped },
  })
}

function setMic(state: SurveyState, action: ActionOf<'setMic'>): SurveyState {
  return withDraft(state, {
    ...state.draft,
    micId: action.micId,
    // Everything that asks "is this mic calibrated?" reads the file.
    importedMic: action.micId === 'imported' ? state.draft.importedMic : null,
    orientation: action.orientation,
  })
}

function importMic(state: SurveyState, action: ActionOf<'micImported'>): SurveyState {
  return withDraft(state, {
    ...state.draft,
    importedMic: action.mic,
    orientation: action.mic.orientation ?? state.draft.orientation,
    micId: 'imported',
  })
}

function setSeatAnchor(state: SurveyState, action: ActionOf<'seatAnchor'>): SurveyState {
  // The draft keeps a copy so a resumed survey draws the rings at the same place.
  return withDraft(
    { ...state, seatAnchor: action.anchor },
    { ...state.draft, seatAnchor: action.anchor },
  )
}

function setSpeakerCheck(state: SurveyState, action: ActionOf<'setSpeakerCheck'>): SurveyState {
  return withDraft(state, { ...state.draft, speakerCheck: action.check })
}

function setLevel(state: SurveyState, action: ActionOf<'setLevel'>): SurveyState {
  return {
    ...state,
    // Going on after a failed test: an older reading says nothing about now.
    level: state.error ? null : state.level,
    levelAccepted: action.level === 'good',
    levelLive: null,
    error: null,
  }
}

function levelReading(state: SurveyState, action: ActionOf<'levelReading'>): SurveyState {
  return {
    ...state,
    level: action.reading,
    levelAccepted: false,
    levelLowered: false,
    levelLive: null,
    busy: null,
    progress: 100,
    error: null,
  }
}

function liveLevel(state: SurveyState, action: ActionOf<'liveLevel'>): SurveyState {
  return { ...state, levelLive: action.levelDb }
}

function lowerTestLevel(state: SurveyState, action: ActionOf<'lowerTestLevel'>): SurveyState {
  return {
    ...withDraft(state, {
      ...state.draft,
      setup: { ...state.draft.setup, testLevelDbfs: action.levelDbfs },
    }),
    levelLowered: true,
  }
}

function levelDone(state: SurveyState): SurveyState {
  return { ...state, level: null, levelAccepted: true, busy: null, progress: 100 }
}

export const setupActions: ActionGroup<
  | 'setArea'
  | 'setSetup'
  | 'swapOutputChannels'
  | 'setMic'
  | 'micImported'
  | 'seatAnchor'
  | 'setSpeakerCheck'
  | 'setLevel'
  | 'levelReading'
  | 'liveLevel'
  | 'lowerTestLevel'
  | 'levelDone'
> = {
  setArea,
  setSetup,
  swapOutputChannels,
  setMic,
  micImported: importMic,
  seatAnchor: setSeatAnchor,
  setSpeakerCheck,
  setLevel,
  levelReading,
  liveLevel,
  lowerTestLevel,
  levelDone,
}
