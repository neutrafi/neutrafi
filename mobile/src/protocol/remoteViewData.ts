import type {
  AreaChoice,
  ApplyData,
  LevelsData,
  ListenData,
  MapRingData,
  MeasureData,
  MeterTone,
  RemoteViewCopy,
  RemoteViewDataMap,
  RemoteViewId,
  ResultsData,
  RingState,
  RoomCard,
  SavedTarget,
  SetupConfirmData,
  SetupRow,
  SpeakerEntry,
  SpeakersData,
  SpotRow,
  StrengthChoice,
  StrengthData,
  TargetData,
  AreaData,
} from './types'

type JsonObject = Record<string, unknown>

/*
 * Narrows the untrusted `remote_view.data` once, when the message arrives.
 * Lenient on purpose: a field of the wrong type becomes undefined, and a
 * malformed list entry is dropped. The screen supplies the fallbacks, so a
 * missing field renders as it always did. Unknown keys are kept.
 */

function isObject(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

const text = (value: unknown): string | undefined => (typeof value === 'string' ? value : undefined)

const finite = (value: unknown): number | undefined =>
  typeof value === 'number' && Number.isFinite(value) ? value : undefined

const flag = (value: unknown): boolean | undefined =>
  typeof value === 'boolean' ? value : undefined

const oneOf = <T extends string>(value: unknown, allowed: readonly T[]): T | undefined =>
  typeof value === 'string' && (allowed as readonly string[]).includes(value)
    ? (value as T)
    : undefined

function objectOf<T>(value: unknown, read: (item: JsonObject) => T): T | undefined {
  return isObject(value) ? read(value) : undefined
}

function listOf<T>(value: unknown, read: (item: JsonObject) => T): T[] | undefined {
  return Array.isArray(value) ? value.filter(isObject).map(read) : undefined
}

function copy(data: JsonObject): RemoteViewCopy {
  return { ...data, title: text(data.title), body: text(data.body) }
}

const setupRow = (item: JsonObject): SetupRow => ({
  ...item,
  label: text(item.label),
  value: text(item.value),
  warn: flag(item.warn),
})

const speakerEntry = (item: JsonObject): SpeakerEntry => ({
  ...item,
  side: text(item.side),
  state: text(item.state),
})

const meterTones: readonly MeterTone[] = ['good', 'warn', 'bad']
const ringStates: readonly RingState[] = ['todo', 'next', 'done']

const mapRing = (item: JsonObject): MapRingData => ({
  ...item,
  xM: finite(item.xM),
  yM: finite(item.yM),
  radiusM: finite(item.radiusM),
  state: oneOf(item.state, ringStates),
})

const areaChoice = (item: JsonObject): AreaChoice => ({
  ...item,
  area: text(item.area),
  label: text(item.label),
  description: text(item.description),
})

const spotRow = (item: JsonObject): SpotRow => ({
  ...item,
  pointId: text(item.pointId),
  label: text(item.label),
  excluded: flag(item.excluded),
})

const roomCard = (item: JsonObject): RoomCard => ({
  ...item,
  id: text(item.id),
  name: text(item.name),
  description: text(item.description),
  selected: flag(item.selected),
})

const savedTarget = (item: JsonObject): SavedTarget => ({
  ...item,
  id: text(item.id),
  name: text(item.name),
  selected: flag(item.selected),
})

const strengthChoice = (item: JsonObject): StrengthChoice => ({
  ...item,
  strength: text(item.strength),
  label: text(item.label),
  description: text(item.description),
})

/** One narrower per view id; the mapped type makes a missing view a compile error. */
const narrowers: { [V in RemoteViewId]: (data: JsonObject) => RemoteViewDataMap[V] } = {
  setup_confirm: (data): SetupConfirmData => ({
    ...copy(data),
    rows: listOf(data.rows, setupRow),
  }),
  speakers: (data): SpeakersData => ({
    ...copy(data),
    speakers: listOf(data.speakers, speakerEntry),
    spacingM: finite(data.spacingM),
  }),
  levels: (data): LevelsData => ({
    ...copy(data),
    prompt: text(data.prompt),
    meter: objectOf(data.meter, (meter) => ({
      ...meter,
      levelDb: finite(meter.levelDb),
      tone: oneOf(meter.tone, meterTones),
    })),
  }),
  area: (data): AreaData => ({
    ...copy(data),
    selected: text(data.selected),
    choices: listOf(data.choices, areaChoice),
  }),
  measure: (data): MeasureData => ({
    ...copy(data),
    status: text(data.status),
    spots: objectOf(data.spots, (spots) => ({
      ...spots,
      captured: finite(spots.captured),
      min: finite(spots.min),
      max: finite(spots.max),
    })),
    settled: flag(data.settled),
    rings: listOf(data.rings, mapRing),
  }),
  results: (data): ResultsData => ({
    ...copy(data),
    lines: Array.isArray(data.lines)
      ? data.lines.filter((line): line is string => typeof line === 'string')
      : undefined,
    spots: listOf(data.spots, spotRow),
  }),
  target: (data): TargetData => ({
    ...copy(data),
    cards: listOf(data.cards, roomCard),
    saved: listOf(data.saved, savedTarget),
    fineTune: objectOf(data.fineTune, (fine) => ({
      ...fine,
      bassDb: finite(fine.bassDb),
      trebleDb: finite(fine.trebleDb),
    })),
    addons: objectOf(data.addons, (addons) => ({
      ...addons,
      night: flag(addons.night),
      dialogue: flag(addons.dialogue),
    })),
  }),
  strength: (data): StrengthData => ({
    ...copy(data),
    selected: text(data.selected),
    rangeNote: text(data.rangeNote),
    choices: listOf(data.choices, strengthChoice),
  }),
  listen: (data): ListenData => ({
    ...copy(data),
    side: text(data.side),
    labels: objectOf(data.labels, (labels) => ({
      ...labels,
      a: text(labels.a),
      b: text(labels.b),
    })),
    blind: objectOf(data.blind, (blind) => ({
      ...blind,
      trialId: text(blind.trialId),
      trial: finite(blind.trial),
      trials: finite(blind.trials),
    })),
  }),
  apply: (data): ApplyData => ({ ...copy(data), status: text(data.status) }),
  done: copy,
  error: copy,
}

/**
 * Narrows `remote_view.data` for the given view. The caller has already
 * checked that `view` is a known id, and `data` is a JSON object.
 */
export function narrowRemoteViewData<V extends RemoteViewId>(
  view: V,
  data: JsonObject,
): RemoteViewDataMap[V] {
  return narrowers[view](data)
}
