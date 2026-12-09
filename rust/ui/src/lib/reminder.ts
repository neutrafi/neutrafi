import type { Profile } from '@/types'

/** Months between re-measure reminders; 0 turns reminders off. */
export type ReminderMonths = 0 | 1 | 3 | 6

/** Choices offered in Settings, in display order. */
export const REMINDER_CHOICES: readonly ReminderMonths[] = [0, 1, 3, 6]

/** Default reminder period (plan §10). */
export const DEFAULT_REMINDER_MONTHS: ReminderMonths = 3

const DAY_MS = 24 * 60 * 60 * 1000

/**
 * Add calendar months in UTC. The day is clamped to the end of the target
 * month, so 31 January plus one month is the last day of February.
 */
export function addMonths(date: Date, months: number): Date {
  const year = date.getUTCFullYear()
  const month = date.getUTCMonth() + months
  const targetYear = year + Math.floor(month / 12)
  const targetMonth = ((month % 12) + 12) % 12
  const lastDay = new Date(Date.UTC(targetYear, targetMonth + 1, 0)).getUTCDate()
  const day = Math.min(date.getUTCDate(), lastDay)
  return new Date(
    Date.UTC(
      targetYear,
      targetMonth,
      day,
      date.getUTCHours(),
      date.getUTCMinutes(),
      date.getUTCSeconds(),
      date.getUTCMilliseconds(),
    ),
  )
}

/** When the reminder falls due, or null when reminders are off. */
export function reminderDueAt(measuredAt: Date, months: ReminderMonths): Date | null {
  return months === 0 ? null : addMonths(measuredAt, months)
}

/** True once `now` has reached the reminder date. */
export function isReminderDue(now: Date, measuredAt: Date, months: ReminderMonths): boolean {
  const due = reminderDueAt(measuredAt, months)
  return due !== null && now.getTime() >= due.getTime()
}

/** Whole calendar months from `from` to `to` (0 when `to` is earlier). */
export function wholeMonthsBetween(from: Date, to: Date): number {
  let months = (to.getUTCFullYear() - from.getUTCFullYear()) * 12
  months += to.getUTCMonth() - from.getUTCMonth()
  if (months > 0 && addMonths(from, months).getTime() > to.getTime()) months -= 1
  return Math.max(0, months)
}

/** Short age text for the profile chip, e.g. "Measured 3 days ago". */
export function profileAgeLabel(now: Date, measuredAt: Date): string {
  const days = Math.floor((now.getTime() - measuredAt.getTime()) / DAY_MS)
  if (days <= 0) return 'Measured today'
  if (days === 1) return 'Measured yesterday'
  const months = wholeMonthsBetween(measuredAt, now)
  if (months === 0) return `Measured ${days} days ago`
  if (months === 1) return 'Measured 1 month ago'
  if (months < 12) return `Measured ${months} months ago`
  return 'Measured over a year ago'
}

/**
 * Measurement date of a room profile: the provenance entry for its room
 * document. Null for other profiles or a missing or unreadable date.
 */
export function measuredAtFromProfile(profile: Profile): Date | null {
  if (profile.correction.mode !== 'room') return null
  const path = profile.correction.path
  const entry = profile.provenance.find((item) => item.source === path)
  if (!entry) return null
  const time = Date.parse(entry.retrievedAt)
  return Number.isNaN(time) ? null : new Date(time)
}

/** Parse a stored setting, falling back to the default for anything unknown. */
export function parseReminderMonths(value: unknown): ReminderMonths {
  return REMINDER_CHOICES.includes(value as ReminderMonths)
    ? (value as ReminderMonths)
    : DEFAULT_REMINDER_MONTHS
}
