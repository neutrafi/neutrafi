import { makePoints } from './draft'
import type { SurveyState } from './types'
import { capturedPoints } from './selectors'
import { type ActionGroup, type ActionOf, withDraft } from './reducerShared'
import { withSetup } from './surveyMic'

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
  return withDraft(state, withSetup(draft, { ...state.draft.setup, ...setup }))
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

function toggleAnchor(state: SurveyState, action: ActionOf<'toggleAnchor'>): SurveyState {
  const anchors = state.draft.anchors.includes(action.id)
    ? state.draft.anchors.filter((id) => id !== action.id)
    : [...state.draft.anchors, action.id]
  return withDraft(state, { ...state.draft, anchors })
}

function testChirps(state: SurveyState): SurveyState {
  return {
    ...state,
    error:
      state.draft.anchors.length >= 2
        ? null
        : 'The mic didn’t hear both speakers. Check the input or move closer.',
  }
}

function setLevel(state: SurveyState, action: ActionOf<'setLevel'>): SurveyState {
  return { ...state, levelAccepted: action.level === 'good', levelLive: null, error: null }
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
  | 'toggleAnchor'
  | 'testChirps'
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
  toggleAnchor,
  testChirps,
  setLevel,
  levelReading,
  liveLevel,
  lowerTestLevel,
  levelDone,
}
