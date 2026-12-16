import { useCallback, useEffect, useState } from 'react'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import { readPref, writePref } from '@/lib/uiPrefs'
import type { Profile } from '@/types'

/** Months between re-measure reminders; 0 turns reminders off. */
export type ReminderMonths = 0 | 1 | 3 | 6

/** Choices offered in Settings, in display order. */
export const REMINDER_CHOICES: readonly ReminderMonths[] = [0, 1, 3, 6]

/** Default reminder period. */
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

/** Settings key for the moment the reminder was snoozed to (ISO date). */
export const SNOOZE_PREF_KEY = 'neutrafi.reminderSnoozedUntil'

/** Days a "Later" click postpones the reminder. */
const SNOOZE_DAYS = 7

/** The chosen reminder period from the preferences file, or the default. */
export async function loadReminderMonths(): Promise<ReminderMonths> {
  const snapshot = await getConfig()
  return parseReminderMonths(snapshot.config.general.reminder_months)
}

/** Remember the chosen reminder period in the preferences file. */
export async function saveReminderMonths(months: ReminderMonths): Promise<void> {
  await setConfigSection('general', { reminder_months: months })
}

/** Live reminder preference shared by Settings, Home and the survey result. */
export function useReminderMonths(): [
  ReminderMonths,
  (months: ReminderMonths) => Promise<void>,
  string | null,
] {
  const [months, setMonths] = useState<ReminderMonths>(DEFAULT_REMINDER_MONTHS)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    void loadReminderMonths()
      .then((value) => {
        if (!cancelled) setMonths(value)
      })
      .catch(() => {})
    void subscribeConfigChanges((snapshot) => {
      if (!cancelled) setMonths(parseReminderMonths(snapshot.config.general.reminder_months))
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])
  const update = useCallback(async (next: ReminderMonths) => {
    try {
      await saveReminderMonths(next)
      setMonths(next)
      setError(null)
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught))
    }
  }, [])
  return [months, update, error]
}

/** When the reminder was snoozed to, or null when it is not snoozed. */
export function readSnoozedUntil(): Date | null {
  const raw = readPref<unknown>(SNOOZE_PREF_KEY, null)
  if (typeof raw !== 'string') return null
  const time = Date.parse(raw)
  return Number.isNaN(time) ? null : new Date(time)
}

/** Snooze the reminder for a week from now. */
export function snoozeReminder(now: Date): void {
  writePref(SNOOZE_PREF_KEY, new Date(now.getTime() + SNOOZE_DAYS * DAY_MS).toISOString())
}

/** Settings label for one reminder period. */
export function reminderLabel(months: ReminderMonths): 'Off' | '1 month' | '3 months' | '6 months' {
  return months === 0 ? 'Off' : months === 1 ? '1 month' : months === 3 ? '3 months' : '6 months'
}
