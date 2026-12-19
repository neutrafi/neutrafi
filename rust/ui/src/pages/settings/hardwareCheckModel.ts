import type { CheckStatus, SweepRoute } from '@/lib/diagnosticsApi'

export type CheckId =
  'devices' | 'sweep' | 'loopback' | 'correction' | 'exclusion' | 'survey' | 'phone'

export interface Result {
  status: CheckStatus
  summary: string
  details: unknown
  answer?: string
}

export type Results = Partial<Record<CheckId, Result>>

export const ORDER: ReadonlyArray<{ id: CheckId; title: string; hint: string }> = [
  {
    id: 'devices',
    title: 'Devices',
    hint: 'Lists inputs and outputs and does a one-step volume write that is restored.',
  },
  {
    id: 'sweep',
    title: 'Sweep playback',
    hint: 'Plays a quiet sweep to the left, right and both channels. Tell us what you heard.',
  },
  {
    id: 'loopback',
    title: 'Loopback measurement',
    hint: 'Plays a quiet sweep and records it through the chosen input to check timing and level.',
  },
  {
    id: 'correction',
    title: 'Correction stage',
    hint: 'Enables a test correction, toggles bypass and checks the crossfade and alignment delay. No audio plays.',
  },
  {
    id: 'exclusion',
    title: 'App exclusions',
    hint: 'Shows whether the live tap is excluding a chosen app. Needs system audio running.',
  },
  {
    id: 'survey',
    title: 'Measurement persistence',
    hint: 'Saves a throwaway synthetic recording, reloads it, verifies its SHA-256 and deletes it.',
  },
  {
    id: 'phone',
    title: 'Phone link',
    hint: 'Remote listener, pinned certificate and whether a paired phone is connected right now. Never shows secrets.',
  },
]

export const STATUS_LABEL: Record<CheckStatus, string> = {
  pass: 'Pass',
  fail: 'Fail',
  skipped: 'Skipped',
  notRun: 'Not run',
}

/** Status pill tone (styles.css .nf-badge). */
export const STATUS_TONE: Record<CheckStatus, string> = {
  pass: 'live',
  fail: 'warning',
  skipped: 'neutral',
  notRun: 'neutral',
}

/** Checks that play or record through Core Audio, so they only run on macOS. */
export const AUDIO_CHECK_IDS: readonly CheckId[] = ['sweep', 'loopback']

export const CHANNEL_CHOICES: ReadonlyArray<{
  route: SweepRoute
  label: string
  channels: number[]
}> = [
  { route: 'left', label: 'Left', channels: [0] },
  { route: 'right', label: 'Right', channels: [1] },
  { route: 'both', label: 'Both', channels: [0, 1] },
]

export function errorText(error: unknown): string {
  if (error && typeof error === 'object' && 'message' in error) {
    return String((error as { message: unknown }).message)
  }
  return String(error)
}
