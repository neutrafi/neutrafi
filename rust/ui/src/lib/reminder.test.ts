import { beforeEach, describe, expect, it } from 'vitest'
import type { Profile } from '@/types'
import {
  DEFAULT_REMINDER_MONTHS,
  REMINDER_PREF_KEY,
  SNOOZE_PREF_KEY,
  addMonths,
  isReminderDue,
  measuredAtFromProfile,
  parseReminderMonths,
  profileAgeLabel,
  readReminderMonths,
  readSnoozedUntil,
  reminderDueAt,
  reminderLabel,
  snoozeReminder,
  wholeMonthsBetween,
  writeReminderMonths,
} from './reminder'

const at = (iso: string) => new Date(iso)

describe('addMonths', () => {
  it('adds calendar months in UTC', () => {
    expect(addMonths(at('2026-03-15T10:00:00Z'), 3).toISOString()).toBe('2026-06-15T10:00:00.000Z')
  })
  it('clamps to the end of a shorter month', () => {
    expect(addMonths(at('2026-01-31T00:00:00Z'), 1).toISOString()).toBe('2026-02-28T00:00:00.000Z')
    expect(addMonths(at('2028-01-31T00:00:00Z'), 1).toISOString()).toBe('2028-02-29T00:00:00.000Z')
  })
  it('crosses year ends', () => {
    expect(addMonths(at('2026-11-30T00:00:00Z'), 3).toISOString()).toBe('2027-02-28T00:00:00.000Z')
  })
})

describe('reminders', () => {
  const measured = at('2026-01-10T12:00:00Z')
  it('defaults to three months', () => {
    expect(DEFAULT_REMINDER_MONTHS).toBe(3)
  })
  it('is off for 0 months', () => {
    expect(reminderDueAt(measured, 0)).toBeNull()
    expect(isReminderDue(at('2030-01-01T00:00:00Z'), measured, 0)).toBe(false)
  })
  it('falls due on the reminder date, not before', () => {
    expect(isReminderDue(at('2026-04-10T11:59:59Z'), measured, 3)).toBe(false)
    expect(isReminderDue(at('2026-04-10T12:00:00Z'), measured, 3)).toBe(true)
    expect(isReminderDue(at('2026-02-10T12:00:00Z'), measured, 1)).toBe(true)
    expect(isReminderDue(at('2026-07-09T00:00:00Z'), measured, 6)).toBe(false)
  })
  it('parses stored settings', () => {
    expect(parseReminderMonths(6)).toBe(6)
    expect(parseReminderMonths(0)).toBe(0)
    expect(parseReminderMonths(2)).toBe(3)
    expect(parseReminderMonths('3')).toBe(3)
    expect(parseReminderMonths(undefined)).toBe(3)
  })
})

describe('profile age', () => {
  const measured = at('2026-01-10T12:00:00Z')
  it('counts whole months', () => {
    expect(wholeMonthsBetween(measured, at('2026-02-10T11:00:00Z'))).toBe(0)
    expect(wholeMonthsBetween(measured, at('2026-02-10T12:00:00Z'))).toBe(1)
    expect(wholeMonthsBetween(measured, at('2025-12-01T00:00:00Z'))).toBe(0)
  })
  it('labels the age', () => {
    expect(profileAgeLabel(at('2026-01-10T20:00:00Z'), measured)).toBe('Measured today')
    expect(profileAgeLabel(at('2026-01-11T13:00:00Z'), measured)).toBe('Measured yesterday')
    expect(profileAgeLabel(at('2026-01-20T12:00:00Z'), measured)).toBe('Measured 10 days ago')
    expect(profileAgeLabel(at('2026-02-11T12:00:00Z'), measured)).toBe('Measured 1 month ago')
    expect(profileAgeLabel(at('2026-05-11T12:00:00Z'), measured)).toBe('Measured 4 months ago')
    expect(profileAgeLabel(at('2027-02-01T12:00:00Z'), measured)).toBe('Measured over a year ago')
    expect(profileAgeLabel(at('2026-01-01T00:00:00Z'), measured)).toBe('Measured today')
  })
})

describe('measuredAtFromProfile', () => {
  const base = {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id: 'room-living-room',
    name: 'Living room',
    provenance: [
      {
        source: 'room/room-living-room/profile.json',
        licence: 'user-supplied measurement; source terms apply',
        retrievedAt: '2026-07-23T00:00:00Z',
        sha256: 'a'.repeat(64),
      },
    ],
  }
  it('reads the room document provenance date', () => {
    const profile = {
      ...base,
      correction: { mode: 'room', path: 'room/room-living-room/profile.json' },
    } as unknown as Profile
    expect(measuredAtFromProfile(profile)?.toISOString()).toBe('2026-07-23T00:00:00.000Z')
  })
  it('returns null for other profiles and bad dates', () => {
    const plain = { ...base, correction: { mode: 'none' } } as unknown as Profile
    expect(measuredAtFromProfile(plain)).toBeNull()
    const otherPath = {
      ...base,
      correction: { mode: 'room', path: 'room/other/profile.json' },
    } as unknown as Profile
    expect(measuredAtFromProfile(otherPath)).toBeNull()
    const badDate = {
      ...base,
      provenance: [{ ...base.provenance[0], retrievedAt: 'yesterday' }],
      correction: { mode: 'room', path: 'room/room-living-room/profile.json' },
    } as unknown as Profile
    expect(measuredAtFromProfile(badDate)).toBeNull()
  })
})

describe('reminder preferences', () => {
  beforeEach(() => window.localStorage.clear())

  it('falls back to the default period when unset or unknown', () => {
    expect(readReminderMonths()).toBe(DEFAULT_REMINDER_MONTHS)
    window.localStorage.setItem(REMINDER_PREF_KEY, JSON.stringify(6))
    expect(readReminderMonths()).toBe(6)
    window.localStorage.setItem(REMINDER_PREF_KEY, JSON.stringify(2))
    expect(readReminderMonths()).toBe(DEFAULT_REMINDER_MONTHS)
    window.localStorage.setItem(REMINDER_PREF_KEY, '"3"')
    expect(readReminderMonths()).toBe(DEFAULT_REMINDER_MONTHS)
    window.localStorage.setItem(REMINDER_PREF_KEY, 'not json')
    expect(readReminderMonths()).toBe(DEFAULT_REMINDER_MONTHS)
  })

  it('stores the chosen period', () => {
    writeReminderMonths(0)
    expect(window.localStorage.getItem(REMINDER_PREF_KEY)).toBe('0')
    expect(readReminderMonths()).toBe(0)
    writeReminderMonths(6)
    expect(readReminderMonths()).toBe(6)
  })

  it('snoozes for seven days', () => {
    const now = new Date('2026-12-09T10:00:00Z')
    expect(readSnoozedUntil()).toBeNull()
    snoozeReminder(now)
    expect(window.localStorage.getItem(SNOOZE_PREF_KEY)).toContain('2026-12-16T10:00:00.000Z')
    expect(readSnoozedUntil()?.toISOString()).toBe('2026-12-16T10:00:00.000Z')
  })

  it('reads the snooze time back and ignores junk', () => {
    window.localStorage.setItem(SNOOZE_PREF_KEY, JSON.stringify('2026-12-16T10:00:00.000Z'))
    expect(readSnoozedUntil()?.toISOString()).toBe('2026-12-16T10:00:00.000Z')
    window.localStorage.setItem(SNOOZE_PREF_KEY, JSON.stringify('yesterday'))
    expect(readSnoozedUntil()).toBeNull()
    window.localStorage.setItem(SNOOZE_PREF_KEY, JSON.stringify(5))
    expect(readSnoozedUntil()).toBeNull()
  })

  it('labels the choices', () => {
    expect(reminderLabel(0)).toBe('Off')
    expect(reminderLabel(1)).toBe('1 month')
    expect(reminderLabel(3)).toBe('3 months')
    expect(reminderLabel(6)).toBe('6 months')
  })
})
