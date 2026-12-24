import type { LiveTracking } from '@/hooks/useLiveTracking'
import { STRENGTH_PRESETS, correctionRange, micRangeFor, type StrengthPreset } from '@/lib/strength'
import { rangeText } from '@/lib/filterSummary'
import { formatTargetDb } from '@/lib/target'
import { notFoundTitle } from '@/lib/speakerCheck'
import {
  AFTER_TEST_BODY,
  afterTest,
  afterTestTitle,
  micGainKind,
  micSensitivityDb,
  seatSplDb,
} from '@/lib/levelPrompts'
import { loadMicLibrary } from '@/lib/micLibrary'
import {
  MAX_SPOTS,
  MIN_SPOTS,
  STEP_INDEX,
  canContinue,
  capturedPoints,
  rejectedTwice,
  replacedDeviceHold,
  spotProgress,
  stopRule,
  strengthCorrection,
  suggestedPoint,
  timingInUse,
  type LevelReading,
  type SurveyArea,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'
import type { RoomAnalysis, RoomCurveInfo } from '@/lib/roomApi'
import {
  addOnActive,
  isRoomPreset,
  roomCardGroups,
  roomPresetName,
  sameRoomTarget,
  withAddOn,
  withFineTune,
  withRoomPreset,
  type SavedRoomTarget,
} from '@/lib/roomTargets'
import { isTauri } from '@/lib/api'
import { testLevelDbfs } from '@/lib/levelPrompts'
import type { ClickOutput, WiredMic } from './trackingApi'
import { RING_RADIUS_M, ringCentres } from '@/lib/autoCapture'
import type { RemoteActionId, RemoteActionNotice, RemoteViewId } from '@/lib/remoteViewApi'

/* ------------------------------------------------------------------ */
/* What the paired phone shows for each survey step (protocol v1.3)    */
/* ------------------------------------------------------------------ */

export interface RemoteViewSpec {
  view: RemoteViewId
  actions: RemoteActionId[]
  data: { title: string; body?: string } & Record<string, unknown>
}

/** Said where the map shows numbered spots only. */
export const NOT_LOCATING = 'Live locating is off, so the map does not show the microphone.'

/** Whether the paired phone follows the survey: desktop app, phone mic, survey open. */
export function remoteFollows(state: SurveyState): boolean {
  return isTauri && state.draft.setup.micSource === 'phone' && state.status === 'active'
}

/**
 * Live locating runs from finding the speakers until measuring ends, with a
 * joined phone streaming its mic or a wired mic on this computer (positions guide only).
 * After a skipped speaker check there is nothing to locate, so a wired mic stops
 * the clicks. A phone goes on, because its level check needs the stream.
 */
export function liveLocating(state: SurveyState, tauri = isTauri): boolean {
  const setup = state.draft.setup
  const micReady =
    setup.micSource === 'phone'
      ? state.phone === 'paired'
      : Boolean(setup.inputUid && setup.outputUid) &&
        (state.stepIndex === STEP_INDEX.speakers || state.draft.speakerCheck !== 'skipped')
  return (
    tauri &&
    micReady &&
    state.stepIndex >= STEP_INDEX.speakers &&
    state.stepIndex <= STEP_INDEX.measure
  )
}

/** Where the clicks of live locating play. */
export function clickOutput({ draft }: SurveyState): ClickOutput {
  const { outputUid, outputPair } = draft.setup
  return { outputUid, outputPair: outputPair ?? 0, levelDbfs: testLevelDbfs(draft) }
}

/** The wired mic live locating streams, or null for a phone mic. */
export function wiredMic(state: SurveyState): WiredMic | null {
  const setup = state.draft.setup
  if (setup.micSource === 'phone' || !setup.inputUid || !setup.outputUid) return null
  return {
    inputUid: setup.inputUid,
    inputChannel: 0,
    sampleRate: setup.sampleRate || 48_000,
  }
}

/** The layout's seat spot (SPOT_LAYOUTS) and the phone map's (LOCAL_PROTOCOL §7). */
const LAYOUT_SEAT = { x: 3.0, y: 2.76 }
const MAP_SEAT = { x: 3.0, y: 2.9 }
const MAP_LEFT = { x: 1.1, y: 0.7 }
const MAP_SPACING_M = 3.8
const MAP_SEAT_DEPTH_M = 2.2
/** Speaker spacing assumed before the grille measures it. */
const DEFAULT_SPACING_M = 2.7

const round = (value: number) => Math.round(value * 1000) / 1000

/**
 * A survey spot on the phone map, placed around the map's seat. Layout
 * offsets from the seat are real metres; they scale as the desktop scales
 * the live dot: across by the speakers, in depth so one speaker spacing in
 * front is the map's seat.
 */
export function phoneMapPoint(
  x: number,
  y: number,
  spacingM: number = DEFAULT_SPACING_M,
): { xM: number; yM: number } {
  return {
    xM: round(MAP_SEAT.x + ((x - LAYOUT_SEAT.x) * MAP_SPACING_M) / spacingM),
    yM: round(MAP_SEAT.y + ((y - LAYOUT_SEAT.y) * MAP_SEAT_DEPTH_M) / spacingM),
  }
}

/**
 * A grille-pair point (left speaker at 0,0, y toward the listener) on the
 * phone map, placed exactly as the desktop places the live dot.
 */
export function phoneMapFromPair(xM: number, yM: number, spacingM: number) {
  return {
    xM: round(MAP_LEFT.x + (xM * MAP_SPACING_M) / spacingM),
    yM: round(MAP_LEFT.y + (yM * MAP_SEAT_DEPTH_M) / spacingM),
  }
}

const AREA_CHOICES: Array<{ area: SurveyArea; label: string; description: string }> = [
  {
    area: 'seat',
    label: 'Just my seat',
    description: 'Best for one listener. Spots stay within about 40 cm of your head.',
  },
  {
    area: 'sofa',
    label: 'Whole sofa',
    description: 'Best when several people listen. Spots spread across the sofa.',
  },
]

const TIMING_LABEL = {
  loopback: 'Loopback cable',
  acoustic: 'Automatic (acoustic)',
  none: 'Off',
} as const

function plural(count: number, one: string): string {
  return `${count} ${one}${count === 1 ? '' : 's'}`
}

function listText(items: string[]): string {
  if (items.length <= 1) return items.join('')
  return `${items.slice(0, -1).join(', ')} and ${items[items.length - 1]}`
}

/**
 * The phone's view for the current step, or null where the step publishes
 * its own (Listen and Apply hold their state in the step).
 */
export function surveyRemoteView(
  state: SurveyState,
  tracking: LiveTracking | null,
  catalog: RoomCurveInfo[] | null,
  saved: readonly SavedRoomTarget[] = [],
): RemoteViewSpec | null {
  const draft = state.draft
  const step = state.stepIndex
  const hold = replacedDeviceHold(state)
  if ((state.error || hold) && step === STEP_INDEX.measure) {
    const body = state.error
      ? `${state.error} Measured spots are saved.`
      : `${hold} Go on in Neutrafi on your computer.`
    return { view: 'error', actions: [], data: { title: 'Measuring paused', body } }
  }
  switch (step) {
    case STEP_INDEX.setup:
      return {
        view: 'setup_confirm',
        actions: ['confirm_setup'],
        data: {
          title: 'Confirm your setup',
          body: 'Found automatically.',
          rows: [
            {
              label: 'Microphone',
              value: draft.setup.micSource === 'phone' ? 'This phone' : draft.setup.input,
            },
            {
              label: 'Mic calibration',
              value: draft.importedMic?.model ?? 'No calibration file',
              warn: !draft.importedMic,
            },
            { label: 'Output', value: draft.setup.output },
            {
              label: 'Channels',
              value: draft.setup.channelMode === 'both' ? 'Both together' : 'Left and right',
            },
            { label: 'Timing', value: TIMING_LABEL[timingInUse(draft.setup)] },
          ],
        },
      }
    case STEP_INDEX.speakers: {
      const held = tracking?.held ?? [false, false]
      const side = (index: 0 | 1) =>
        held[index]
          ? 'found'
          : tracking?.grilleFailed
            ? 'failed'
            : tracking?.running && (index === 0 || held[0])
              ? 'listening'
              : 'waiting'
      const next = !held[0] ? 'left' : !held[1] ? 'right' : null
      return {
        view: 'speakers',
        actions: ['retry', ...continueAction(state)],
        data: {
          title: 'Find your speakers',
          body: tracking?.grilleFailed
            ? `${notFoundTitle(held)}. Check that both are on, turn them up a little and try again. You can also continue without it; the map then does not show the phone.`
            : next
              ? `${next === 'right' ? 'Now hold' : 'Hold'} the phone 2–3 cm from the ${next} speaker.`
              : tracking?.grille?.swapped
                ? 'Left and right are swapped. Choose Swap channels in Neutrafi on your computer.'
                : 'Both speakers found.',
          speakers: [
            { side: 'left', state: side(0) },
            { side: 'right', state: side(1) },
          ],
          ...(tracking?.grille ? { spacingM: tracking.grille.spacingM } : {}),
        },
      }
    }
    case STEP_INDEX.levels: {
      const level = state.level
      const starting = tracking?.starting === true
      if (level === null || state.busy === 'level' || state.error || starting) {
        return {
          view: 'levels',
          actions: state.busy === 'level' || starting ? [] : ['retry', ...continueAction(state)],
          data: {
            title: 'Set your levels',
            ...(state.busy === 'level'
              ? { prompt: 'Playing a test sound…', body: 'Stay still and quiet.' }
              : starting
                ? { prompt: 'Starting the microphone…' }
                : state.error
                  ? { prompt: 'The test could not run', body: state.error }
                  : {
                      prompt: state.levelAccepted ? 'No level check' : 'Not checked yet',
                      body: 'Set your speakers to your usual volume and sit at your main seat. Then test the level.',
                    }),
            ...(state.levelLive !== null
              ? { meter: { levelDb: state.levelLive, tone: 'warn' } }
              : {}),
          },
        }
      }
      const { card, splDb } = levelCard(state, level)
      const tone = level.state === 'good' ? 'good' : level.state === 'clipping' ? 'bad' : 'warn'
      return {
        view: 'levels',
        actions: ['retry', ...continueAction(state)],
        data: {
          title: 'Set your levels',
          prompt: afterTestTitle(card, splDb),
          body: card === 'good' ? undefined : AFTER_TEST_BODY[card],
          meter: { levelDb: state.levelLive ?? level.levelDb, tone },
        },
      }
    }
    case STEP_INDEX.area:
      return {
        view: 'area',
        // The area locks once a spot is measured.
        actions: [
          ...(capturedPoints(state).length === 0 ? (['choose_area'] as const) : []),
          ...continueAction(state),
        ],
        data: {
          title: 'Where do you listen?',
          body: 'Either way, the first spot is your seat.',
          choices: AREA_CHOICES,
          selected: draft.area,
        },
      }
    case STEP_INDEX.measure:
      return measureView(state, tracking)
    case STEP_INDEX.results: {
      const analysis = state.analysis
      const captured = capturedPoints(state)
      const lines = [plural(captured.length, 'spot') + ' measured']
      if (analysis?.modes.length) {
        const modes = analysis.modes.slice(0, 3).map((mode) => String(Math.round(mode.hz)))
        lines.push(`Room modes at ${listText(modes)} Hz`)
      }
      if (analysis && analysis.rt60S !== null) lines.push(`RT60 ${analysis.rt60S.toFixed(2)} s`)
      const match = analysis?.levelMatchDb
      if (match !== undefined && match !== null && Math.abs(match) >= 0.05) {
        lines.push(
          `${match > 0 ? 'Left' : 'Right'} is ${Math.abs(match).toFixed(1)} dB louder than ${match > 0 ? 'right' : 'left'}`,
        )
      }
      return {
        view: 'results',
        actions: ['remove_spot', ...continueAction(state)],
        data: {
          title: 'Results',
          body: 'Open Neutrafi on your computer for the graphs.',
          lines,
          spots: captured.map((point) => ({
            pointId: point.id,
            label: `Spot ${point.label}${point.note ? ` · ${point.note.toLowerCase()}` : ''}`,
            excluded: !point.active,
          })),
        },
      }
    }
    case STEP_INDEX.target: {
      const target = draft.roomTarget
      const custom = Boolean(target.custom)
      // Until the library loads, the phone shows the chosen card alone.
      const library = catalog
        ? roomCardGroups(catalog, false)
            .flatMap((group) => group.cards)
            .filter((card) => isRoomPreset(card.id))
            .map((card) => ({
              id: card.id,
              name: card.name,
              description: card.description,
              selected: !custom && card.id === target.preset,
            }))
        : [
            {
              id: target.preset,
              name: roomPresetName(target.preset),
              description: '',
              selected: !custom,
            },
          ]
      // A custom curve is edited on the computer; the phone shows it as the choice.
      const cards = custom
        ? [
            {
              id: 'custom',
              name: 'Custom',
              description: `Based on ${roomPresetName(target.preset)}`,
              selected: true,
            },
            ...library,
          ]
        : library
      return {
        view: 'target',
        actions: ['pick_target', 'fine_tune', 'set_addon', ...continueAction(state)],
        data: {
          title: 'Choose your target',
          cards,
          fineTune: { ...target.fineTune },
          addons: {
            night: addOnActive(target, 'night'),
            dialogue: addOnActive(target, 'dialogue'),
          },
          // Ids are positions: names may hold characters a protocol id cannot.
          saved: saved.map((entry, index) => ({
            id: `saved:${index}`,
            name: entry.name,
            selected: sameRoomTarget(entry.target, target),
          })),
        },
      }
    }
    case STEP_INDEX.strength: {
      const range = micRangeFor(draft)
      const micRange = correctionRange(draft)
      return {
        view: 'strength',
        actions: ['set_strength', ...continueAction(state)],
        data: {
          title: 'Correction strength',
          choices: (Object.keys(STRENGTH_PRESETS) as StrengthPreset[]).map((strength) => ({
            strength,
            label: STRENGTH_PRESETS[strength].label,
            description: STRENGTH_PRESETS[strength].description,
          })),
          selected: draft.correction.strength,
          ...(range === 'phoneBass'
            ? {
                rangeNote: `Corrects ${rangeText(micRange)}: the bass, where a phone mic is reliable.`,
              }
            : {}),
        },
      }
    }
    default:
      return null
  }
}

/** The card the computer shows for a level reading. */
function levelCard({ draft, inputs, levelLowered }: SurveyState, level: LevelReading) {
  const splDb = seatSplDb(level, micSensitivityDb(draft, loadMicLibrary()))
  return { card: afterTest(level, micGainKind(draft, inputs), splDb, levelLowered), splDb }
}

/** A noisy room may be accepted, as Keep going does on the computer. */
function keepsNoise(state: SurveyState): boolean {
  return (
    state.stepIndex === STEP_INDEX.levels &&
    state.level !== null &&
    levelCard(state, state.level).card === 'noisy'
  )
}

/** Continue, when the computer's Continue would move on now. */
function continueAction(state: SurveyState): RemoteActionId[] {
  return state.busy === null && (canContinue(state) || keepsNoise(state)) ? ['continue'] : []
}

/** Setup, Measure, Listen and Apply have their own actions to move on. */
const CONTINUE_STEPS: number[] = [
  STEP_INDEX.speakers,
  STEP_INDEX.levels,
  STEP_INDEX.area,
  STEP_INDEX.results,
  STEP_INDEX.target,
  STEP_INDEX.strength,
]

function measureView(state: SurveyState, tracking: LiveTracking | null): RemoteViewSpec {
  const stop = stopRule(state)
  const progress = spotProgress(state)
  const next = suggestedPoint(state)
  const live = Boolean(tracking?.running && tracking.grille)
  const dot = tracking?.position?.dot ?? null
  const spacingM = tracking?.grille?.spacingM ?? DEFAULT_SPACING_M
  // Once the seat is measured with locating on, rings sit around the real seat
  // in the dot's own frame, so the phone's dot and rings agree.
  const anchored = tracking?.grille
    ? ringCentres(state.draft.points, state.seatAnchor ?? null)
    : null
  const centres = new Map(anchored?.map((centre) => [centre.id, centre]))
  const rings = state.draft.points
    .filter((point) => !point.skipped)
    .map((point) => {
      const centre = centres.get(point.id)
      return {
        ...(centre
          ? phoneMapFromPair(centre.xM, centre.yM, spacingM)
          : phoneMapPoint(point.x, point.y, spacingM)),
        radiusM: round((RING_RADIUS_M * MAP_SPACING_M) / spacingM),
        state: point.captured ? 'done' : point.id === next?.id ? 'next' : 'todo',
      }
    })
  const room = state.analysis?.room as RoomAnalysis | undefined
  const settle = state.convergence ?? room?.convergence ?? null
  const retry = state.retry && state.retry.pointId === next?.id ? state.retry : null
  const retrying = retry !== null && retry.attempts === 1 && state.busy === 'capture'
  const asking = retry !== null && retry.attempts >= 2 && state.busy === null
  const status = retrying
    ? 'Retrying…'
    : asking && retry
      ? `Spot ${retry.label} did not measure cleanly`
      : state.busy === 'capture'
        ? 'Hold still…'
        : stop.settled
          ? 'Results have settled.'
          : typeof settle?.changeDb === 'number' && Number.isFinite(settle.changeDb)
            ? `Results settling: ${settle.changeDb.toFixed(1)} dB change`
            : live
              ? dot?.tracking === 'lost' || dot?.tracking === 'searching'
                ? "Can't hear the clicks — move closer to the seat."
                : 'Hold still inside the ring to measure.'
              : 'Go to the glowing ring and hold the mic at ear height.'
  const actions: RemoteActionId[] = []
  const canSkip = next !== null && next.id !== state.draft.points[0]?.id
  if (asking) {
    actions.push('retry')
    if (canSkip) actions.push('skip')
  } else if (!retrying && !stop.settled && !stop.atCap && state.busy === null) {
    if (!live) actions.push('start_capture')
    if (canSkip) actions.push('skip')
  }
  if (stop.canStop && state.busy === null && !asking) actions.push('stop_here')
  return {
    view: 'measure',
    actions,
    data: {
      title: 'Measure',
      body:
        asking && retry
          ? rejectedTwice(state, retry)
          : live
            ? 'Move to a glowing ring. Hold still inside it to measure.'
            : NOT_LOCATING,
      status,
      spots: { captured: progress.captured, min: MIN_SPOTS, max: MAX_SPOTS },
      settled: stop.settled,
      rings,
    },
  }
}

/**
 * The Listen step's phone view: either a blind round or the Before/After
 * compare. Kept here so every view the desktop publishes has one builder.
 */
export function listenRemoteView(input: {
  side: 'before' | 'after'
  offsetDb: number | null
  trial: {
    trialId: string
    trial: number
    trials: number
    playing: 'x' | 'y'
    /** An answer counts only after both were played. */
    heardBoth: boolean
  } | null
  blindActive: boolean
  blindBody?: string
  hasRoom: boolean
}): RemoteViewSpec {
  if (input.trial) {
    return {
      view: 'listen',
      actions: input.trial.heardBoth ? ['ab_select', 'blind_answer'] : ['ab_select'],
      data: {
        title: 'Blind test',
        body: input.trial.heardBoth ? 'Which do you prefer?' : 'Play X and Y first.',
        side: input.trial.playing === 'y' ? 'b' : 'a',
        labels: { a: 'X', b: 'Y' },
        blind: {
          trialId: input.trial.trialId,
          trial: input.trial.trial,
          trials: input.trial.trials,
        },
      },
    }
  }
  return {
    view: 'listen',
    actions: !input.hasRoom ? [] : input.blindActive ? ['apply'] : ['ab_select', 'apply'],
    data: {
      title: 'Listen',
      body: input.blindActive
        ? input.blindBody
        : input.offsetDb !== null
          ? `Levels matched (${formatTargetDb(input.offsetDb)} dB)`
          : undefined,
      side: input.side === 'before' ? 'a' : 'b',
      labels: { a: 'Before', b: 'After' },
    },
  }
}

function record(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' ? (value as Record<string, unknown>) : {}
}

/**
 * Carry out a phone action for the generic steps. Returns false for actions
 * this step does not take, so a step that owns its view can handle them.
 */
export function runRemoteAction(
  notice: RemoteActionNotice,
  state: SurveyState,
  engine: SurveyEngine,
  tracking: LiveTracking | null,
  saved: readonly SavedRoomTarget[] = [],
): boolean {
  const value = record(notice.value)
  switch (notice.action) {
    case 'confirm_setup':
      if (state.stepIndex !== STEP_INDEX.setup) return false
      engine.next()
      return true
    case 'retry':
      if (state.stepIndex === STEP_INDEX.speakers) tracking?.restart()
      else if (state.stepIndex === STEP_INDEX.measure) {
        const retry = state.retry
        const next = suggestedPoint(state)
        if (!retry || retry.pointId !== next?.id || retry.attempts < 2 || state.busy !== null) {
          return false
        }
        void engine.retryPoint(retry.pointId)
      } else return false
      return true
    case 'choose_area':
      if (value.area !== 'seat' && value.area !== 'sofa') return false
      if (capturedPoints(state).length > 0) return false
      engine.setArea(value.area)
      return true
    case 'start_capture':
      if (state.stepIndex !== STEP_INDEX.measure || state.busy !== null) return false
      void engine.capturePoint()
      return true
    case 'skip': {
      const next = suggestedPoint(state)
      if (state.stepIndex !== STEP_INDEX.measure || state.busy !== null || !next) return false
      engine.skipPoint(next.id)
      return true
    }
    case 'stop_here':
      if (state.stepIndex !== STEP_INDEX.measure || !stopRule(state).canStop) return false
      engine.finishEarly()
      return true
    case 'continue':
      if (!CONTINUE_STEPS.includes(state.stepIndex) || continueAction(state).length === 0) {
        return false
      }
      if (keepsNoise(state)) engine.setLevelState('good')
      engine.next()
      return true
    case 'remove_spot': {
      // Removal only, as the person chose it; a removed spot stays removed here.
      const point = state.draft.points.find((candidate) => candidate.id === value.pointId)
      if (state.stepIndex !== STEP_INDEX.results || !point?.active) return false
      engine.togglePoint(point.id)
      return true
    }
    case 'pick_target': {
      const targetId = value.targetId
      if (typeof targetId !== 'string') return false
      const savedTarget = /^saved:\d+$/.test(targetId)
        ? saved[Number(targetId.slice(6))]
        : undefined
      if (savedTarget) {
        engine.setRoomTarget(savedTarget.target)
        return true
      }
      if (!isRoomPreset(targetId)) return false
      engine.setRoomTarget(withRoomPreset(state.draft.roomTarget, targetId))
      return true
    }
    case 'fine_tune': {
      const { bassDb, trebleDb } = value
      if (typeof bassDb !== 'number' || typeof trebleDb !== 'number') return false
      if (!Number.isFinite(bassDb) || !Number.isFinite(trebleDb)) return false
      // withFineTune clamps to the validated range.
      engine.setRoomTarget(withFineTune(state.draft.roomTarget, { bassDb, trebleDb }))
      return true
    }
    case 'set_addon': {
      const { addon, enabled } = value
      if ((addon !== 'night' && addon !== 'dialogue') || typeof enabled !== 'boolean') return false
      engine.setRoomTarget(withAddOn(state.draft.roomTarget, addon, enabled))
      return true
    }
    case 'set_strength': {
      const strength = value.strength
      if (strength !== 'gentle' && strength !== 'normal' && strength !== 'strong') return false
      engine.setCorrection(strengthCorrection(strength))
      return true
    }
    default:
      return false
  }
}
