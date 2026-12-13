import { describe, expect, it } from 'vitest'
import type { RoomCurveInfo } from './roomApi'
import {
  DEFAULT_ROOM_TARGET,
  MAX_SAVED_TARGETS,
  addOnActive,
  buildRoomTarget,
  clampFineTune,
  comparePreset,
  defaultRoomPreset,
  isPersonalised,
  normalizeRoomTarget,
  predictTowardTarget,
  roomAddOns,
  roomCardGroups,
  sameRoomTarget,
  saveRoomTargetAs,
  withAddOn,
  withFineTune,
  withRoomPreset,
} from './roomTargets'

function card(id: string, group: RoomCurveInfo['group'], pro = false, isDefault = false) {
  return {
    id,
    name: id,
    group,
    description: '',
    evidence: '',
    bestFor: '',
    watchOut: '',
    pro,
    default: isDefault,
  }
}

const catalog: RoomCurveInfo[] = [
  card('studioFlat', 'standards'),
  card('livingRoomWarm', 'research', false, true),
  card('naturalSlope', 'research'),
  card('cinemaLarge', 'standards', true),
  card('movieImpact', 'neutrafiMode'),
  card('night', 'addOn'),
  card('dialogue', 'addOn'),
  card('ituBs1116', 'overlay', true),
]

describe('room target cards', () => {
  it('groups cards in display order and hides Pro cards and add-ons', () => {
    const groups = roomCardGroups(catalog, false)
    expect(groups.map((group) => group.label)).toEqual(['Research', 'Standards', 'Neutrafi modes'])
    expect(groups[0].cards.map((entry) => entry.id)).toEqual(['livingRoomWarm', 'naturalSlope'])
    expect(groups[1].cards.map((entry) => entry.id)).toEqual(['studioFlat'])
  })

  it('shows Pro cards and QA overlays with the Pro filter on', () => {
    const groups = roomCardGroups(catalog, true)
    expect(groups.map((group) => group.label)).toEqual([
      'Research',
      'Standards',
      'Neutrafi modes',
      'QA overlays',
    ])
    expect(groups[1].cards.map((entry) => entry.id)).toEqual(['studioFlat', 'cinemaLarge'])
  })

  it('lists add-ons as chips and picks the catalog default', () => {
    expect(roomAddOns(catalog).map((entry) => entry.id)).toEqual(['night', 'dialogue'])
    expect(defaultRoomPreset(catalog)).toBe('livingRoomWarm')
    expect(defaultRoomPreset([])).toBe('livingRoomWarm')
  })
})

describe('room target values', () => {
  it('clamps fine-tune to ±6 dB on 0.1 dB', () => {
    expect(clampFineTune(9)).toBe(6)
    expect(clampFineTune(-7.5)).toBe(-6)
    expect(clampFineTune(1.04)).toBe(1)
    expect(clampFineTune(Number.NaN)).toBe(0)
  })

  it('normalises old or partial targets to valid ones', () => {
    expect(normalizeRoomTarget(undefined)).toEqual(DEFAULT_ROOM_TARGET)
    const fixed = normalizeRoomTarget({
      preset: 'nope' as never,
      adaptiveSlopeDbPerOct: -4,
      fineTune: { bassDb: 20, trebleDb: -20 },
      nightAmount: 3,
    })
    expect(fixed).toEqual({
      preset: 'livingRoomWarm',
      adaptiveSlopeDbPerOct: -1.2,
      fineTune: { bassDb: 6, trebleDb: -6 },
      nightAmount: 1,
      dialogue: false,
    })
  })

  it('builds a target from a card, fine-tune and add-ons', () => {
    expect(buildRoomTarget('naturalSlope', { bassDb: 1, trebleDb: 8 }, { night: true })).toEqual({
      preset: 'naturalSlope',
      adaptiveSlopeDbPerOct: -0.7,
      fineTune: { bassDb: 1, trebleDb: 6 },
      nightAmount: 1,
      dialogue: false,
    })
  })

  it('keeps fine-tune and add-ons when the card changes', () => {
    let target = withFineTune(DEFAULT_ROOM_TARGET, { bassDb: 2 })
    target = withAddOn(target, 'dialogue', true)
    expect(isPersonalised(target)).toBe(true)
    target = withRoomPreset(target, 'studioFlat')
    expect(target.preset).toBe('studioFlat')
    expect(target.fineTune.bassDb).toBe(2)
    expect(addOnActive(target, 'dialogue')).toBe(true)
    expect(addOnActive(withAddOn(target, 'night', true), 'night')).toBe(true)
    expect(isPersonalised(DEFAULT_ROOM_TARGET)).toBe(false)
  })

  it('compares targets by value', () => {
    expect(sameRoomTarget(DEFAULT_ROOM_TARGET, buildRoomTarget('livingRoomWarm'))).toBe(true)
    expect(sameRoomTarget(DEFAULT_ROOM_TARGET, buildRoomTarget('studioFlat'))).toBe(false)
  })
})

describe('saved room targets', () => {
  it('adds, replaces by name and refuses past the limit', () => {
    const first = saveRoomTargetAs([], '  Movie night ', DEFAULT_ROOM_TARGET)
    expect(first).toEqual({
      ok: true,
      list: [{ name: 'Movie night', target: DEFAULT_ROOM_TARGET }],
    })
    if (!first.ok) return
    const flat = buildRoomTarget('studioFlat')
    const replaced = saveRoomTargetAs(first.list, 'Movie night', flat)
    expect(replaced.ok && replaced.list).toEqual([{ name: 'Movie night', target: flat }])

    const full = Array.from({ length: MAX_SAVED_TARGETS }, (_, index) => ({
      name: `T${index}`,
      target: DEFAULT_ROOM_TARGET,
    }))
    expect(saveRoomTargetAs(full, 'One more', flat).ok).toBe(false)
    expect(saveRoomTargetAs(full, 'T3', flat).ok).toBe(true)
    expect(saveRoomTargetAs([], '   ', flat).ok).toBe(false)
    expect(saveRoomTargetAs([], 'x'.repeat(65), flat).ok).toBe(false)
  })
})

describe('predicted result', () => {
  it('moves the measurement toward the target within the boost and cut limits', () => {
    const measured = [
      { hz: 50, db: -10 },
      { hz: 100, db: 15 },
      { hz: 1000, db: 1 },
    ]
    const target = [
      { hz: 20, db: 0 },
      { hz: 20000, db: 0 },
    ]
    expect(predictTowardTarget(measured, target).map((point) => point.db)).toEqual([-4, 3, 0])
    expect(predictTowardTarget(measured, [])).toEqual([])
  })
})

describe('custom curves on room targets', () => {
  const custom = {
    points: [
      { hz: 20, db: 4 },
      { hz: 1000, db: 0 },
      { hz: 20000, db: -6 },
    ],
  }

  it('keeps a valid custom curve and drops an invalid one', () => {
    expect(normalizeRoomTarget({ ...DEFAULT_ROOM_TARGET, custom }).custom).toEqual(custom)
    const unsorted = {
      points: [
        { hz: 1000, db: 0 },
        { hz: 20, db: 4 },
      ],
    }
    expect(normalizeRoomTarget({ ...DEFAULT_ROOM_TARGET, custom: unsorted }).custom).toBeUndefined()
    expect('custom' in normalizeRoomTarget(DEFAULT_ROOM_TARGET)).toBe(false)
  })

  it('picking a card leaves the custom curve; fine-tune keeps it', () => {
    const target = normalizeRoomTarget({ ...DEFAULT_ROOM_TARGET, custom })
    expect(withRoomPreset(target, 'relaxed').custom).toBeUndefined()
    expect(withFineTune(target, { bassDb: 1 }).custom).toEqual(custom)
  })

  it('compares custom curves', () => {
    const target = normalizeRoomTarget({ ...DEFAULT_ROOM_TARGET, custom })
    expect(sameRoomTarget(target, DEFAULT_ROOM_TARGET)).toBe(false)
    expect(sameRoomTarget(target, normalizeRoomTarget({ ...DEFAULT_ROOM_TARGET, custom }))).toBe(
      true,
    )
    const saved = saveRoomTargetAs([], 'Mine', target)
    expect(saved.ok && saved.list[0].target.custom).toEqual(custom)
  })
})

describe('comparePreset', () => {
  const cards = [
    card('livingRoomWarm', 'research'),
    card('naturalSlope', 'research'),
    card('classicHifi', 'research'),
  ]
  const target = buildRoomTarget('livingRoomWarm')

  it('defaults to the first other card and follows a choice or none', () => {
    expect(comparePreset(cards, target, undefined)).toBe('naturalSlope')
    expect(comparePreset(cards, target, 'classicHifi')).toBe('classicHifi')
    expect(comparePreset(cards, target, 'livingRoomWarm')).toBe('naturalSlope')
    expect(comparePreset(cards, target, 'none')).toBeNull()
    const withPro = [card('studioFlat', 'standards', true), ...cards]
    expect(comparePreset(withPro, target, undefined)).toBe('naturalSlope')
    expect(comparePreset(withPro, target, 'studioFlat')).toBe('studioFlat')
  })
})
