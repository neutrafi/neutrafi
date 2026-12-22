import type { StatusTone } from '@/components/StatusBadge'

/**
 * Every status word of the main switch, with the colour it is shown in. The
 * tray menu and the command line have theirs in Rust (`SWITCH_NAME`).
 */
const STATUS = {
  on: { label: 'Correction on', tone: 'live' },
  off: { label: 'Correction off', tone: 'danger' },
  /** Off, and Neutrafi is out of the audio path. */
  aside: { label: 'Direct to device', tone: 'danger' },
  idle: { label: 'Not running', tone: 'warning' },
  fault: { label: 'Stopped', tone: 'danger' },
  bypassed: { label: 'Bypassed', tone: 'bypassed' },
} as const satisfies Record<string, { label: string; tone: StatusTone }>

/** Laid over a chart of filters that are not in the sound now. */
export const NOT_APPLIED = { off: STATUS.off.label, bypassed: STATUS.bypassed.label }

/** Reason and button of the notice that a page's settings are not heard. */
export const SWITCH_IS_OFF = 'Correction is off'
export const TURN_SWITCH_ON = 'Turn Correction on'

/** Windows: the user has to change the output first; `EffectSetupNotice` says how. */
export function needsOutputChange(effectState?: string): boolean {
  return ['not_set_up', 'not_installed', 'enhancements_off'].includes(effectState ?? '')
}

/** Windows: the output keeps correction from running, so a Start button cannot help. */
export function blockedByOutput(effectState?: string): boolean {
  return needsOutputChange(effectState) || effectState === 'unsupported_format'
}

/** The one status of the correction; "on" needs audio really running. */
export function correctionStatus({
  enabled,
  bypassed,
  running,
  faulted = false,
  steppedAside = false,
}: {
  enabled: boolean
  bypassed: boolean
  running: boolean
  faulted?: boolean
  steppedAside?: boolean
}): (typeof STATUS)[keyof typeof STATUS] {
  // shortcut: Bit-perfect needs the source rate, which no platform reports yet. Once it does, return Bit-perfect here when the device runs at that rate with volume at 100 %.
  if (!enabled) return steppedAside ? STATUS.aside : STATUS.off
  if (!running) return STATUS.idle
  if (faulted) return STATUS.fault
  return bypassed ? STATUS.bypassed : STATUS.on
}
