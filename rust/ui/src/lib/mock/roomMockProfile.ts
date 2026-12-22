import type { CustomCurve, Profile } from '../../types'
import * as api from '../api'
import { ApiError } from '../api'
import { interpolateDb, isValidCustomCurve } from '../customCurve'
import { parseMicCalibration, micFileSha256 } from '../micFile'
import { saveRoomTargetAs } from '../roomTargets'
import { mockRoomCurve } from './curves'
import type {
  RoomCurveInfo,
  RoomDesignResult,
  RoomMicSummary,
  RoomPoint,
  RoomSaveInput,
  RoomSaveResult,
  RoomTargetSpec,
} from '../roomApi'
import { mockState } from './mockState'
import { browserAnalysis, nextId } from './roomMockAnalysis'
import { deviationFor } from './roomMockDesign'

function slug(value: string): string {
  const base = value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
  return base || 'room'
}

function browserProfile(name: string, input: RoomSaveInput, id = `room-${slug(name)}`): Profile {
  const bands = input.design.bands.map((band) => ({
    enabled: true,
    kind: (band.kind ?? 'peaking') as 'peaking' | 'lowShelf' | 'highShelf',
    frequencyHz: band.hz,
    gainDb: band.gainDb,
    q: band.q,
    channel: band.channel ?? ('both' as const),
  }))
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id,
    name,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: input.analysis.sampleRate,
      channelMap: ['L', 'R'],
    },
    correction: {
      mode: 'room',
      profileId: id,
      path: `room/${id}/profile.json`,
      sha256: 'a'.repeat(64),
      bands,
      preampDb: input.design.preampDb,
      channelDelayMs: input.design.channelDelayMs,
      target: input.design.roomTarget ?? undefined,
    },
    eq: {
      target: {
        preset: 'preference',
        params: input.design.targetParams,
        shape: { earGainDb: 0 },
      },
    },
    safety: {
      headroomDb: Math.max(0, -input.design.preampDb),
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [
      {
        source: `room/${id}/profile.json`,
        licence:
          input.analysis.kind === 'simulated'
            ? 'synthetic image-source simulation; no third-party data'
            : 'user-supplied measurement; source terms apply',
        retrievedAt: new Date().toISOString(),
        sha256: 'b'.repeat(64),
      },
    ],
  }
}

/** Like the desktop: a name another profile already has gets the next free number. */
async function freeName(name: string): Promise<string> {
  const taken = (await api.profileList()).profiles.map((profile) => profile.name.toLowerCase())
  const [, stem, last] = /^(.*) (\d{1,2})$/.exec(name) ?? [null, name, '1']
  let free = name
  for (let number = Number(last) + 1; taken.includes(free.toLowerCase()); number += 1)
    free = `${stem} ${number}`
  return free
}

/** Like the desktop: another measurement of the same name gets the next free number. */
async function saveSlot(input: RoomSaveInput, source: string): Promise<string> {
  const base = `room-${slug(input.name)}`
  for (let number = 1; ; number += 1) {
    const id = number === 1 ? base : `${base}-${number}`
    const taken = await api.profileGet(id).catch(() => null)
    if (!taken || mockState.mockRoomSources.get(id) === source) return id
  }
}

export async function mockSaveProfile(input: RoomSaveInput): Promise<RoomSaveResult> {
  const source = input.analysis.surveyId || input.analysis.analysisId
  const id = input.profileId ?? (await saveSlot(input, source))
  const replaced = await api.profileGet(id).catch(() => null)
  if (input.profileId && replaced?.correction.mode !== 'room') {
    throw new ApiError({
      code: 'room.save.unknown_profile',
      message: `no room profile with id ${id}`,
    })
  }
  let profile = browserProfile(replaced?.name ?? (await freeName(input.name)), input, id)
  if (replaced?.correction.mode === 'room') {
    profile = {
      ...profile,
      output: replaced.output,
      correction: { ...profile.correction, savedTargets: replaced.correction.savedTargets },
    } as Profile
    const versions = mockState.mockProfileVersions.get(id) ?? {}
    versions.previous = replaced
    delete versions.refined
    mockState.mockProfileVersions.set(id, versions)
  }
  if (profile.correction.mode === 'room') {
    for (const { name, target } of input.savedTargets ?? []) {
      const kept = saveRoomTargetAs(profile.correction.savedTargets ?? [], name, target)
      if (kept.ok) profile.correction.savedTargets = kept.list
    }
  }
  mockState.mockRoomSources.set(id, source)
  const saved = await api.profileSave(profile)
  const activate = input.activate !== false
  if (activate) await api.profileActivate(saved.id, input.output)
  return {
    profile: saved,
    roomProfilePath: `room/${saved.id}/profile.json`,
    irPath: `room/${saved.id}/ir/impulse.wav`,
    irPaths: [`room/${saved.id}/ir/impulse.wav`],
    sha256: 'c'.repeat(64),
    activated: activate,
  }
}

/** Gentle downward tilt with 0 dB at 1 kHz: the browser mock's target curve. */
function mockTargetTilt(hz: number): number {
  return -Math.log2(hz / 1000)
}

export const browserTargetCatalog: RoomCurveInfo[] = [
  {
    id: 'livingRoomWarm',
    name: 'Living-room warm',
    group: 'research',
    description: 'Based on Harman in-room preference research (Olive, Welti & McMullin, AES 2013).',
    evidence: 'Blind listening test',
    bestFor: 'Most music and films at home. The Neutrafi default.',
    watchOut: 'Listeners in the study differed by up to 17 dB in preferred bass.',
    pro: false,
    default: true,
  },
  {
    id: 'studioFlat',
    name: 'Studio flat',
    group: 'standards',
    description: 'Flat in-room response, the near-field studio convention.',
    evidence: 'Standard practice',
    bestFor: 'Desk monitors closer than about 1.2 m, and treated rooms.',
    watchOut: 'In normal rooms listeners rate flat as thin and bright.',
    pro: false,
    default: false,
  },
  {
    id: 'night',
    name: 'Night',
    group: 'addOn',
    description: 'Adds bass and a touch of treble as volume drops.',
    evidence: 'Add-on · dynamic',
    bestFor: 'Late night and low volume.',
    watchOut: 'It fades out as you turn up.',
    pro: false,
    default: false,
  },
]

export function mockTargetCurve(target: RoomTargetSpec): RoomPoint[] {
  // Browser mock: the custom curve, or a gentle downward tilt with 0 dB at 1 kHz.
  const custom = target.custom
  return Array.from({ length: 96 }, (_, index) => {
    const hz = 20 * 1000 ** (index / 95)
    return { hz, db: custom ? interpolateDb(custom.points, hz) : mockTargetTilt(hz) }
  })
}

/** Browser mock of `parse_curve_text`: `frequency gain` lines, comments, one header. */
export function browserParseCurve(text: string): CustomCurve {
  const fail = (message: string, line?: number): never => {
    throw new ApiError({ code: 'room.target.curve', message, line })
  }
  const points: { hz: number; db: number }[] = []
  let headerSeen = false
  text.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trim().replace(/^\uFEFF/, '')
    if (line === '' || /^(\*|#|;|\/\/|")/.test(line)) return
    const fields = line.includes(';')
      ? line.split(';').map((field) => field.trim().replace(',', '.'))
      : line.split(/[\s,]+/)
    const [hz, db] = fields.filter((field) => field !== '').map(Number)
    if (Number.isFinite(hz) && Number.isFinite(db)) {
      points.push({ hz, db })
    } else if (points.length === 0 && !headerSeen) {
      headerSeen = true
    } else {
      fail(`line ${index + 1} is not a frequency and gain pair: "${line}"`, index + 1)
    }
  })
  if (points.length < 2) fail(`a custom curve needs at least 2 points (got ${points.length})`)
  points.sort((a, b) => a.hz - b.hz)
  const offset = interpolateDb(points, 1000)
  const curve = { points: points.map((point) => ({ hz: point.hz, db: point.db - offset })) }
  if (!isValidCustomCurve(curve)) fail('points must be inside 10 Hz-24 kHz and ±30 dB, once each')
  return curve
}

export function mockExportCurve(curve: CustomCurve): string {
  return [
    '* Neutrafi custom target, 0 dB at 1 kHz',
    ...curve.points.map((point) => `${point.hz.toFixed(3)} ${point.db.toFixed(3)}`),
    '',
  ].join('\n')
}

export function browserRedesign(profileId: string, roomTarget: RoomTargetSpec): RoomDesignResult {
  const measured = mockRoomCurve('average')
  const target = measured.map((point) => ({ hz: point.hz, db: mockTargetTilt(point.hz) }))
  const correction = measured.map((point, index) =>
    Math.max(-12, Math.min(6, target[index].db - point.db)),
  )
  const corrected = measured.map((point, index) => ({
    hz: point.hz,
    db: point.db + correction[index],
  }))
  return {
    designId: nextId('design'),
    analysisId: profileId,
    sampleRate: 48_000,
    bands: [],
    preampDb: 0,
    measured,
    target,
    corrected,
    correction: measured.map((point, index) => ({ hz: point.hz, db: correction[index] })),
    deviationBefore: deviationFor(
      measured,
      measured.map((point) => point.db),
      target.map((point) => point.db),
    ),
    deviationAfter: deviationFor(
      measured,
      corrected.map((point) => point.db),
      target.map((point) => point.db),
    ),
    caps: {
      maxBoostDb: 6,
      maxCutDb: 12,
      maxBands: 16,
      minHz: 20,
      maxHz: 10_000,
      nullDepthDb: 6,
      nullWidthOctaves: 1 / 6,
      maxQ: 18,
      amount: 1,
    },
    targetParams: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
    channels: null,
    channelDelayMs: { left: 0, right: 0 },
    roomTarget,
    correctLevel: false,
  }
}

export async function mockRestoreProfile(profileId: string, version: string): Promise<Profile> {
  if (version !== 'previous' && version !== 'refined') {
    throw new ApiError({
      code: 'room.restore.version',
      message: `unknown saved profile version \`${version}\``,
    })
  }
  const slot = mockState.mockProfileVersions.get(profileId)
  const target = version === 'previous' ? slot?.previous : slot?.refined
  if (!slot || !target) {
    throw new ApiError({
      code: 'room.restore.missing',
      message: `there is no saved earlier filter for profile \`${profileId}\``,
    })
  }
  const current = await api.profileGet(profileId)
  const restored = await api.profileSave(structuredClone(target))
  slot[version === 'previous' ? 'refined' : 'previous'] = current
  delete slot[version]
  return restored
}

export async function mockApplyTarget(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<Profile> {
  // Browser mock: a profile in the mock store keeps its name and filters.
  const stored = await api.profileGet(profileId).catch(() => null)
  if (stored?.correction.mode === 'room') {
    return api.profileSave({ ...stored, correction: { ...stored.correction, target: roomTarget } })
  }
  const design = browserRedesign(profileId, roomTarget)
  const saved = browserProfile('Room', {
    name: 'Room',
    analysis: browserAnalysis('simulated', 'Browser mock of a saved room', design.measured, 48_000),
    design,
  })
  if (saved.correction.mode === 'room') {
    saved.id = profileId
    saved.correction.profileId = profileId
    saved.correction.target = roomTarget
  }
  return saved
}

export async function mockMicImport(text: string): Promise<RoomMicSummary> {
  const parsed = parseMicCalibration(text, 'calibration.txt')
  if (!parsed.ok) {
    const first = parsed.errors[0]
    throw new ApiError({
      code: 'room.mic.line',
      message: first?.message ?? 'Calibration file could not be parsed.',
      line: first?.line,
    })
  }
  const calibration = parsed.calibration
  const reference = calibration.points.reduce((best, point) =>
    Math.abs(point.hz - 1000) < Math.abs(best.hz - 1000) ? point : best,
  )
  return {
    model: calibration.model,
    serial: calibration.serial,
    orientation: calibration.orientation === null ? null : String(calibration.orientation),
    sensFactorDb: null,
    sensitivityDbfsAt94Db: calibration.sensitivityDb,
    minHz: calibration.lowHz,
    maxHz: calibration.highHz,
    pointCount: calibration.pointCount,
    points: calibration.points.map((point) => ({ hz: point.hz, db: point.db })),
    correction: calibration.points.map((point) => ({
      hz: point.hz,
      db: -(point.db - reference.db),
    })),
    polarity: 'response',
    sha256: await micFileSha256(text),
  }
}

export const base64ToBytes = (text: string): Uint8Array =>
  Uint8Array.from(atob(text), (c) => c.charCodeAt(0))
