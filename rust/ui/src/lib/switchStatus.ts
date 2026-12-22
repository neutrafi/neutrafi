import type { StatusTone } from '@/components/StatusBadge'

/** Reason and button of the notice that a page's settings are not heard. */
export const SWITCH_IS_OFF = 'Neutrafi is off'
export const TURN_SWITCH_ON = 'Turn Neutrafi on'

/** Windows: the output has no effect yet; `EffectSetupNotice` offers the setup. */
export function needsSetup(effectState?: string): boolean {
  return effectState === 'not_set_up' || effectState === 'not_installed'
}

/** Windows: the output keeps correction from running, so a Start button cannot help. */
export function blockedByOutput(effectState?: string): boolean {
  return needsSetup(effectState) || effectState === 'unsupported_format'
}

/**
 * The one status text of the main switch, with the colour it is shown in: what
 * it does to the sound of the output that plays. "On" needs audio really
 * running. The tray and the command line say the same, from
 * `CorrectionSnapshot::status` in Rust.
 */
export function switchStatus({
  enabled,
  bypassed,
  running,
  correctionName,
  eqPlays,
  faulted = false,
  steppedAside = false,
}: {
  enabled: boolean
  bypassed: boolean
  running: boolean
  /** The correction that plays, or null without one. */
  correctionName: string | null
  /** The EQ or the target changes the sound now. */
  eqPlays: boolean
  faulted?: boolean
  /** Off, and Neutrafi is out of the audio path. */
  steppedAside?: boolean
}): { label: string; tone: StatusTone } {
  // shortcut: Bit-perfect needs the source rate, which no platform reports yet. Once it does, return Bit-perfect here when the device runs at that rate with volume at 100 %.
  if (!enabled) {
    return { label: steppedAside ? 'Direct to device' : 'Off · Original sound', tone: 'danger' }
  }
  if (!running) return { label: 'Not running', tone: 'warning' }
  if (faulted) return { label: 'Stopped', tone: 'danger' }
  if (bypassed) {
    return { label: `Bypassed · ${eqPlays ? 'EQ only' : 'Original sound'}`, tone: 'bypassed' }
  }
  const plays = correctionName ?? (eqPlays ? 'EQ only' : 'Nothing to change')
  return { label: `On · ${plays}`, tone: 'live' }
}
