/**
 * Room target library: pure helpers over the `room_target_catalog` cards.
 *
 * The catalog (names, groups, descriptions) and the curves come from Rust
 * (`nf_target::room`). This module only orders, filters and combines them,
 * and mirrors the validation ranges so the UI never sends a target the
 * profile store rejects.
 */
import { isValidCustomCurve } from './customCurve'
import type { RoomCurveGroup, RoomCurveInfo } from './roomApi'
import type { Profile, ResponsePoint, RoomTarget, RoomTargetPreset } from '@/types'

/** `nf_target::room::FINE_TUNE_RANGE_DB`. */
export const FINE_TUNE_RANGE_DB = { min: -6, max: 6 } as const
export const FINE_TUNE_STEP_DB = 0.5
/** `nf_target::room::DEFAULT_ADAPTIVE_SLOPE` and `ADAPTIVE_SLOPE_RANGE`. */
const DEFAULT_ADAPTIVE_SLOPE = -0.7
const ADAPTIVE_SLOPE_RANGE = { min: -1.2, max: -0.3 } as const
/** `nf_profile::MAX_SAVED_ROOM_TARGETS` and `MAX_SAVED_ROOM_TARGET_NAME_CHARS`. */
export const MAX_SAVED_TARGETS = 16
export const MAX_SAVED_TARGET_NAME_CHARS = 64

const DEFAULT_ROOM_PRESET: RoomTargetPreset = 'livingRoomWarm'

/** Card names for labels outside the library (the step meta), from the copy sheet. */
const PRESET_NAMES: Record<RoomTargetPreset, string> = {
  livingRoomWarm: 'Living-room warm',
  naturalSlope: 'Natural slope',
  roomAdaptive: 'Room-adaptive',
  classicHifi: 'Classic hi-fi',
  studioFlat: 'Studio flat',
  studioReference: 'Studio reference',
  cinemaLarge: 'Cinema, large room',
  cinemaSmall: 'Cinema, small room',
  movieImpact: 'Movie impact',
  relaxed: 'Relaxed',
  tightBass: 'Tight bass',
}

const GROUPS: { group: Exclude<RoomCurveGroup, 'addOn'>; label: string }[] = [
  { group: 'research', label: 'Research' },
  { group: 'standards', label: 'Standards' },
  { group: 'neutrafiMode', label: 'Neutrafi modes' },
  { group: 'overlay', label: 'QA overlays' },
]

export interface RoomCardGroup {
  group: RoomCurveGroup
  label: string
  cards: RoomCurveInfo[]
}

export const DEFAULT_ROOM_TARGET: RoomTarget = {
  preset: DEFAULT_ROOM_PRESET,
  adaptiveSlopeDbPerOct: DEFAULT_ADAPTIVE_SLOPE,
  fineTune: { bassDb: 0, trebleDb: 0 },
  nightAmount: 0,
  dialogue: false,
}

export function isRoomPreset(id: string): id is RoomTargetPreset {
  return Object.prototype.hasOwnProperty.call(PRESET_NAMES, id)
}

export function roomPresetName(preset: RoomTargetPreset): string {
  return PRESET_NAMES[preset] ?? PRESET_NAMES[DEFAULT_ROOM_PRESET]
}

/** The target a room correction was designed to, or null for any other profile. */
export function roomTargetName({ correction }: Profile): string | null {
  if (correction.mode !== 'room') return null
  if (correction.target?.custom) return 'Custom'
  return roomPresetName(correction.target?.preset ?? DEFAULT_ROOM_PRESET)
}

/** Target cards grouped in display order; Pro cards only with `pro` on. Add-ons are chips, not cards. */
export function roomCardGroups(catalog: RoomCurveInfo[], pro: boolean): RoomCardGroup[] {
  return GROUPS.map(({ group, label }) => ({
    group,
    label,
    cards: catalog.filter((card) => card.group === group && (pro || !card.pro)),
  })).filter((entry) => entry.cards.length > 0)
}

/** The add-on chips (Night, Dialogue) in catalog order. */
export function roomAddOns(catalog: RoomCurveInfo[]): RoomCurveInfo[] {
  return catalog.filter((card) => card.group === 'addOn')
}

/** The catalog's default card, or Living-room warm. */
export function defaultRoomPreset(catalog: RoomCurveInfo[]): RoomTargetPreset {
  const card = catalog.find((entry) => entry.default && isRoomPreset(entry.id))
  return card && isRoomPreset(card.id) ? card.id : DEFAULT_ROOM_PRESET
}

/** A fine-tune value inside the validated range, on 0.1 dB; non-finite reads as 0. */
export function clampFineTune(db: number): number {
  if (!Number.isFinite(db)) return 0
  const clamped = Math.min(FINE_TUNE_RANGE_DB.max, Math.max(FINE_TUNE_RANGE_DB.min, db))
  return Math.round(clamped * 10) / 10
}

function clampRange(value: unknown, min: number, max: number, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value)
    ? Math.min(max, Math.max(min, value))
    : fallback
}

/** A valid room target from stored or partial input; missing fields take the defaults. */
export function normalizeRoomTarget(raw?: Partial<RoomTarget> | null): RoomTarget {
  if (!raw) return { ...DEFAULT_ROOM_TARGET, fineTune: { ...DEFAULT_ROOM_TARGET.fineTune } }
  return {
    preset:
      typeof raw.preset === 'string' && isRoomPreset(raw.preset) ? raw.preset : DEFAULT_ROOM_PRESET,
    adaptiveSlopeDbPerOct: clampRange(
      raw.adaptiveSlopeDbPerOct,
      ADAPTIVE_SLOPE_RANGE.min,
      ADAPTIVE_SLOPE_RANGE.max,
      DEFAULT_ADAPTIVE_SLOPE,
    ),
    fineTune: {
      bassDb: clampFineTune(raw.fineTune?.bassDb ?? 0),
      trebleDb: clampFineTune(raw.fineTune?.trebleDb ?? 0),
    },
    nightAmount: clampRange(raw.nightAmount, 0, 1, 0),
    dialogue: raw.dialogue === true,
    ...(isValidCustomCurve(raw.custom)
      ? { custom: { points: raw.custom.points.map((point) => ({ ...point })) } }
      : {}),
  }
}

/** A room target from a card, fine-tune and add-ons. Night on is full strength. */
export function buildRoomTarget(
  preset: RoomTargetPreset,
  fineTune: { bassDb: number; trebleDb: number } = { bassDb: 0, trebleDb: 0 },
  addOns: { night?: boolean; dialogue?: boolean } = {},
): RoomTarget {
  return normalizeRoomTarget({
    preset,
    adaptiveSlopeDbPerOct: DEFAULT_ADAPTIVE_SLOPE,
    fineTune,
    nightAmount: addOns.night ? 1 : 0,
    dialogue: addOns.dialogue === true,
  })
}

/** Fine-tune and add-ons stack on the selected card, so switching keeps them. Picking a card leaves a custom curve. */
export function withRoomPreset(target: RoomTarget, preset: RoomTargetPreset): RoomTarget {
  return normalizeRoomTarget({ ...target, preset, custom: undefined })
}

export function withFineTune(
  target: RoomTarget,
  patch: Partial<RoomTarget['fineTune']>,
): RoomTarget {
  return normalizeRoomTarget({ ...target, fineTune: { ...target.fineTune, ...patch } })
}

/** Toggle an add-on chip by its catalog id (`night`, `dialogue`). */
export function withAddOn(target: RoomTarget, id: string, on: boolean): RoomTarget {
  if (id === 'night') return normalizeRoomTarget({ ...target, nightAmount: on ? 1 : 0 })
  if (id === 'dialogue') return normalizeRoomTarget({ ...target, dialogue: on })
  return target
}

export function addOnActive(target: RoomTarget, id: string): boolean {
  if (id === 'night') return target.nightAmount > 0
  if (id === 'dialogue') return target.dialogue
  return false
}

/** Fine-tune or an add-on turns the card into "Your target". */
export function isPersonalised(target: RoomTarget): boolean {
  return (
    target.fineTune.bassDb !== 0 ||
    target.fineTune.trebleDb !== 0 ||
    target.nightAmount > 0 ||
    target.dialogue
  )
}

export function sameRoomTarget(a: RoomTarget, b: RoomTarget): boolean {
  const left = normalizeRoomTarget(a)
  const right = normalizeRoomTarget(b)
  return (
    left.preset === right.preset &&
    (left.preset !== 'roomAdaptive' ||
      left.adaptiveSlopeDbPerOct === right.adaptiveSlopeDbPerOct) &&
    left.fineTune.bassDb === right.fineTune.bassDb &&
    left.fineTune.trebleDb === right.fineTune.trebleDb &&
    left.nightAmount === right.nightAmount &&
    left.dialogue === right.dialogue &&
    JSON.stringify(left.custom ?? null) === JSON.stringify(right.custom ?? null)
  )
}

export type SavedRoomTarget = { name: string; target: RoomTarget }

/** The "Compare with" choice that turns comparing off. */
export const NO_COMPARE = 'none'

/**
 * The card compared with `target`: the chosen one, none, or by default the
 * first other card that is not a Pro curve, so the default never depends on
 * the Pro switch.
 */
export function comparePreset(
  cards: readonly RoomCurveInfo[],
  target: RoomTarget,
  choice: string | null | undefined,
): RoomTargetPreset | null {
  if (choice === NO_COMPARE) return null
  const options = cards.filter((card) => isRoomPreset(card.id) && card.id !== target.preset)
  const card =
    options.find((option) => option.id === choice) ?? options.find((option) => !option.pro)
  return card && isRoomPreset(card.id) ? card.id : null
}

/**
 * `list` with `target` saved as `name`. The same name (after trimming)
 * replaces that entry; a new name past the limit is refused.
 */
export function saveRoomTargetAs(
  list: readonly SavedRoomTarget[],
  name: string,
  target: RoomTarget,
): { ok: true; list: SavedRoomTarget[] } | { ok: false; error: string } {
  const trimmed = name.trim()
  if (trimmed.length === 0) return { ok: false, error: 'Name the target first.' }
  if ([...trimmed].length > MAX_SAVED_TARGET_NAME_CHARS) {
    return { ok: false, error: `Use at most ${MAX_SAVED_TARGET_NAME_CHARS} characters.` }
  }
  const entry = { name: trimmed, target: normalizeRoomTarget(target) }
  const index = list.findIndex((saved) => saved.name.trim() === trimmed)
  if (index >= 0) {
    return { ok: true, list: list.map((saved, at) => (at === index ? entry : saved)) }
  }
  if (list.length >= MAX_SAVED_TARGETS) {
    return { ok: false, error: `A room keeps at most ${MAX_SAVED_TARGETS} saved targets.` }
  }
  return { ok: true, list: [...list, entry] }
}

function interpolateDb(points: ResponsePoint[], hz: number): number {
  if (points.length === 0) return 0
  if (hz <= points[0].hz) return points[0].db
  const last = points[points.length - 1]
  if (hz >= last.hz) return last.db
  const upper = points.findIndex((point) => point.hz >= hz)
  const a = points[upper - 1]
  const b = points[upper]
  const t = Math.log2(hz / a.hz) / (Math.log2(b.hz / a.hz) || 1)
  return a.db + (b.db - a.db) * t
}

/**
 * Rough predicted result before a design exists: the measurement moved toward
 * the target, limited to +6 dB boost and −12 dB cut. The real prediction
 * comes from the designer once the filter is built.
 */
export function predictTowardTarget(
  measured: ResponsePoint[],
  target: ResponsePoint[],
  limits: { maxBoostDb: number; maxCutDb: number } = { maxBoostDb: 6, maxCutDb: 12 },
): ResponsePoint[] {
  if (target.length === 0) return []
  return measured.map((point) => {
    const goal = interpolateDb(target, point.hz)
    const change = Math.max(-limits.maxCutDb, Math.min(limits.maxBoostDb, goal - point.db))
    return { hz: point.hz, db: point.db + change }
  })
}
