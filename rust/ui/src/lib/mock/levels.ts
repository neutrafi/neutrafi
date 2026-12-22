import type { LevelReading, LevelState } from '../survey/types'

function defaultBands(levelDb: number, noiseFloorDb: number) {
  return {
    full: { rmsDbfs: levelDb, peakDbfs: levelDb + 5.3, noiseFloorDbfs: noiseFloorDb },
    low: { rmsDbfs: levelDb - 1.6, peakDbfs: levelDb + 3.2, noiseFloorDbfs: noiseFloorDb + 6 },
    mid: { rmsDbfs: levelDb - 2.7, peakDbfs: levelDb + 2.6, noiseFloorDbfs: noiseFloorDb - 2 },
    high: { rmsDbfs: levelDb - 5.4, peakDbfs: levelDb + 0.1, noiseFloorDbfs: noiseFloorDb - 6 },
  }
}

/** Browser-preview and test level readings; never used by the desktop path. */
export const LEVEL_READINGS: Record<LevelState, LevelReading> = {
  'too-quiet': {
    state: 'too-quiet',
    levelDb: -51.4,
    noiseFloorDb: -68,
    snrDb: 16.6,
    bands: defaultBands(-51.4, -68),
    clipping: 'none',
    driftMs: 0.4,
    title: 'The mic hears almost nothing.',
    fix: 'Raise the interface gain or choose another input.',
  },
  good: {
    state: 'good',
    levelDb: -18.2,
    noiseFloorDb: -64,
    snrDb: 46,
    bands: defaultBands(-18.2, -64),
    clipping: 'none',
    driftMs: 0.3,
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
  },
  clipping: {
    state: 'clipping',
    levelDb: 0.4,
    noiseFloorDb: -62,
    snrDb: 62.4,
    bands: defaultBands(0.4, -62),
    clipping: '12 samples',
    driftMs: 0.4,
    title: 'The input is clipping.',
    fix: 'Lower the gain by 6 dB.',
  },
  noisy: {
    state: 'noisy',
    levelDb: -21.4,
    noiseFloorDb: -38,
    snrDb: 16.6,
    bands: defaultBands(-21.4, -38),
    clipping: 'none',
    driftMs: 0.5,
    title: 'Noise is too high below 120 Hz.',
    fix: 'Pause HVAC or close the window.',
  },
  processed: {
    state: 'processed',
    levelDb: -24.6,
    noiseFloorDb: -120,
    snrDb: 95.4,
    bands: defaultBands(-24.6, -120),
    clipping: 'none',
    driftMs: 0.3,
    title: 'The microphone changes the sound.',
    fix: 'Turn off noise suppression, echo cancellation and automatic gain for it, or use another microphone.',
  },
}
