/** The two words for a Correction switch that is off. */
export function correctionOffWord(steppedAside: boolean): string {
  return steppedAside ? 'Direct to device' : 'Correction off'
}

/** The one status word for the correction state; "on" needs audio really running. */
export function correctionStatusWord(
  enabled: boolean,
  bypassed: boolean,
  running: boolean,
  faulted = false,
  steppedAside = false,
): string {
  // shortcut: Bit-perfect needs the source rate, which no platform reports yet. Once it does, return Bit-perfect here when the device runs at that rate with volume at 100 %.
  if (!enabled) return correctionOffWord(steppedAside)
  if (!running) return 'Not running'
  if (faulted) return 'Stopped'
  return bypassed ? 'Bypassed' : 'Correction on'
}
