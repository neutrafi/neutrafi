import { describe, expect, it } from 'vitest'
import type { CorrectionSnapshot } from '@/types'
import type { AppsState } from './appsApi'
import { litStages } from './signalStages'

function appsState(patch: Partial<AppsState> = {}): AppsState {
  return {
    platform: 'mac',
    processingEnabled: true,
    duckingEnabled: false,
    duckLevel: 35,
    apps: [
      {
        id: 'com.spotify.client',
        name: 'Spotify',
        identifier: 'com.spotify.client',
        initial: 'S',
        color: '#24453A',
        level: 100,
        muted: false,
        status: 'active',
        activity: 0,
        playing: true,
        pinned: false,
        changed: true,
      },
    ],
    hiddenApps: [],
    exclusions: [],
    ...patch,
  }
}

function snapshot(patch: Partial<CorrectionSnapshot> = {}): CorrectionSnapshot {
  return {
    output: 'out-main',
    correctionName: null,
    correctionError: null,
    settings: { enabled: true, source: 'room', bands: [], preampDb: 0 },
    bypassed: false,
    eqHeard: true,
    eqActive: true,
    targetActive: false,
    compareOffsetDb: 0,
    headroomDb: -2.4,
    preampDb: 0,
    peakGainDb: 0,
    peakFrequencyHz: 0,
    stageCount: 2,
    sampleRate: 48_000,
    channelDelayMs: [0, 0],
    ...patch,
  }
}

const lit = (correction: CorrectionSnapshot | null, apps: AppsState | null = null, live = true) =>
  [...litStages(live, correction, apps)].sort()

describe('lit stages of the signal path', () => {
  it('lights Output while audio flows and each stage only while it acts', () => {
    expect(lit(null)).toEqual(['Output'])
    expect(lit(snapshot())).toEqual(['Correction', 'EQ', 'Output', 'Safety'])
    expect(lit(snapshot(), null, false)).toEqual([])
    // A flat profile and a flat EQ with the switch on change nothing.
    expect(lit(snapshot({ stageCount: 0, eqActive: false, headroomDb: 0 }))).toEqual(['Output'])
    // A target is a filter of its own, next to a flat EQ.
    const target = { stageCount: 0, eqActive: false, targetActive: true, headroomDb: 0 }
    expect(lit(snapshot(target))).toEqual(['EQ', 'Output'])
    expect(lit(snapshot({ headroomDb: -0.01 }))).not.toContain('Safety')
  })

  it('darkens the EQ with Neutrafi, except in a comparison', () => {
    const off = { enabled: false, source: 'room' as const, bands: [], preampDb: 0 }
    expect(lit(snapshot({ settings: off, eqHeard: false, headroomDb: 0 }))).toEqual(['Output'])
    const bypassed = { bypassed: true, headroomDb: 0 }
    expect(lit(snapshot({ ...bypassed, eqHeard: false }))).toEqual(['Output'])
    expect(lit(snapshot({ ...bypassed, eqHeard: true }))).toEqual(['EQ', 'Output'])
  })

  it('lights Apps for a per-app level, mute or ducking the engine applies', () => {
    const acts = (state: AppsState) => lit(null, state).includes('Apps')
    const [app] = appsState().apps
    expect(acts(appsState())).toBe(false)
    expect(acts(appsState({ apps: [{ ...app, level: 60 }] }))).toBe(true)
    expect(acts(appsState({ apps: [{ ...app, muted: true }] }))).toBe(true)
    expect(acts(appsState({ duckingEnabled: true }))).toBe(true)
    expect(acts(appsState({ duckingEnabled: true, duckLevel: 100 }))).toBe(false)
    // Excluded apps bypass the engine; levels the engine cannot apply do not count.
    expect(acts(appsState({ apps: [{ ...app, level: 60, status: 'excluded' }] }))).toBe(false)
    const noGain = {
      perAppVolume: false,
      perAppMute: false,
      listProcesses: true,
      exclusions: true,
      exclusionsApplied: true,
      ducking: false,
      activityMeter: false,
      systemMixer: false,
      maxLevel: 200,
    }
    const limited = { apps: [{ ...app, level: 60, muted: true }], duckingEnabled: true }
    expect(acts(appsState({ ...limited, capabilities: noGain }))).toBe(false)
  })
})
