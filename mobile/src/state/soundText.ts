/** A sample rate as devices name it: 44.1 kHz, 48 kHz. */
export function rateText(hz: number): string {
  return `${Number((hz / 1000).toFixed(1))} kHz`
}
