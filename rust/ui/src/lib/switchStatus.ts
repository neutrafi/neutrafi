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
  plays,
  faulted = false,
  measuring = false,
  steppedAside = false,
}: {
  enabled: boolean
  bypassed: boolean
  running: boolean
  /** What is in the sound, from `CorrectionSnapshot.plays`; empty while it is not known. */
  plays: string
  faulted?: boolean
  /** Not running only because the sound of a measurement plays. */
  measuring?: boolean
  /** Off, and Neutrafi is out of the audio path. */
  steppedAside?: boolean
}): { label: string; tone: StatusTone } {
  // shortcut: Bit-perfect needs the source rate, which no platform reports yet. Once it does, return Bit-perfect here when the device runs at that rate with volume at 100 %.
  const naming = (state: string) => (plays ? `${state} · ${plays}` : state)
  if (!enabled) {
    return { label: steppedAside ? 'Direct to device' : naming('Off'), tone: 'danger' }
  }
  if (!running) {
    return measuring
      ? { label: 'Measuring', tone: 'measuring' }
      : { label: 'Not running', tone: 'warning' }
  }
  if (faulted) return { label: 'Stopped', tone: 'danger' }
  if (bypassed) return { label: naming('Bypassed'), tone: 'bypassed' }
  return { label: naming('On'), tone: 'live' }
}
