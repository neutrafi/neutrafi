import { describe, expect, it } from 'vitest'
import { camillaDspYaml, impulseWavBytes } from '@/lib/irExport'
import { defaultSettings } from '@/lib/eq'
import type { Profile } from '@/types'

const profile: Profile = {
  schemaVersion: 1,
  kind: 'neutrafi.profile',
  id: 'room-known',
  name: 'Known filter',
  output: { platform: 'any', deviceUid: 'any', sampleRate: 48000, channelMap: ['L', 'R'] },
  correction: {
    mode: 'room',
    profileId: 'room-known',
    path: 'room/room-known/profile.json',
    sha256: 'a'.repeat(64),
    preampDb: -1.5,
    bands: [
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 320,
        gainDb: -6,
        q: 2,
        channel: 'both',
      },
    ],
  },
  tone: { target: { preset: 'flat' }, userEq: defaultSettings() },
  safety: { headroomDb: 1.5, autoGain: true, limiterCeilingDbfs: -0.3 },
  latencyMode: 'zeroLatency',
  provenance: [],
}

describe('irExport', () => {
  it('writes CamillaDSP 4.1 filters and a two-channel pipeline', () => {
    const text = camillaDspYaml(profile)
    expect(text).toContain('type: Peaking')
    expect(text).toContain('freq: 320.000')
    expect(text).toContain('gain: -6.000')
    expect(text).toContain('channels: [0]')
    expect(text).toContain('channels: [1]')
    expect(text).toContain('      - band_1')
  })

  it('writes a mono 32-bit float WAV impulse response at the chosen rate', () => {
    const bytes = impulseWavBytes(profile, 44100)
    const view = new DataView(bytes.buffer)
    expect(String.fromCharCode(...bytes.slice(0, 4))).toBe('RIFF')
    expect(view.getUint16(20, true)).toBe(3)
    expect(view.getUint16(22, true)).toBe(1)
    expect(view.getUint32(24, true)).toBe(44100)
    expect(view.getUint16(34, true)).toBe(32)
  })
})
