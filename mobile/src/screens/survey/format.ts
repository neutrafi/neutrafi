/** True minus, like the rest of the app. */
export const signed = (value: number) => (value < 0 ? `−${-value}` : String(value))

/** Fine-tune readout, e.g. `+1.0`, `0.0`, `−0.5`. */
export function fmtBands(value: number): string {
  if (value > 0) return `+${value.toFixed(1)}`
  if (value < 0) return `−${(-value).toFixed(1)}`
  return '0.0'
}

export function clampFineTune(value: number): number {
  return Math.min(6, Math.max(-6, Math.round(value * 2) / 2))
}
