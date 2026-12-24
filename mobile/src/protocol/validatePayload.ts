import {
  boolean,
  fail,
  hex32,
  id,
  integer,
  list,
  number,
  oneOf,
  optional,
  record,
  text,
  token,
  utf8Length,
  type JsonObject,
} from './checks'
import { narrowRemoteViewData } from './remoteViewData'
import {
  PROTOCOL_VERSION,
  type AuthMethod,
  type Capability,
  type ErrorCode,
  type MessageType,
  type Platform,
  type RemoteActionId,
  type RemoteViewId,
} from './types'

/** Longest `phone_log` text, in UTF-8 bytes. */
const MAX_LOG_BYTES = 131_072

const PLATFORMS: readonly Platform[] = ['ios', 'android', 'other']
const CAPABILITIES: readonly Capability[] = [
  'control',
  'survey_mic',
  'remote_actions',
  'mic_stream',
  'motion',
  'switch_output',
  'phone_log',
]
const AUTH_METHODS: readonly AuthMethod[] = ['pairing_token', 'pairing_code', 'session_token']
const ERROR_CODES: readonly ErrorCode[] = [
  'unsupported_version',
  'not_authenticated',
  'pairing_invalid',
  'pairing_expired',
  'rate_limited',
  'unknown_message',
  'invalid_argument',
  'not_available',
  'permission_denied',
  'survey_not_active',
  'capture_rejected',
  'message_too_large',
  'stale_view',
  'internal',
]
const PROFILE_KINDS = ['speaker', 'headphone', 'none'] as const
const POINT_STATUSES = ['pending', 'current', 'captured'] as const
const GUIDANCE_ACTIONS = ['move', 'hold', 'wait', 'done'] as const
const SURVEY_END_REASONS = ['completed', 'cancelled', 'desktop_ended'] as const

const REMOTE_VIEWS: readonly RemoteViewId[] = [
  'setup_confirm',
  'speakers',
  'levels',
  'area',
  'measure',
  'results',
  'target',
  'strength',
  'listen',
  'apply',
  'done',
  'error',
]
const REMOTE_ACTIONS: readonly RemoteActionId[] = [
  'confirm_setup',
  'choose_area',
  'start_capture',
  'retry',
  'skip',
  'stop_here',
  'continue',
  'remove_spot',
  'pick_target',
  'fine_tune',
  'set_addon',
  'set_strength',
  'ab_select',
  'blind_answer',
  'keep_previous',
  'apply',
]
const VALUELESS_ACTIONS: readonly RemoteActionId[] = [
  'confirm_setup',
  'start_capture',
  'retry',
  'skip',
  'stop_here',
  'continue',
  'keep_previous',
  'apply',
]

const upTo = (max: number) => (value: unknown, path: string) => text(value, path, max)
const unixMs = (value: unknown, path: string) => integer(value, path, 0, Number.MAX_SAFE_INTEGER)
const within = (min: number, max: number) => (value: unknown, path: string) =>
  number(value, path, min, max)

/**
 * Capability lists drop names this build does not know (v1.3, §5.3); every
 * entry must still be a string. All other enums stay strict.
 */
function validateCapabilities(owner: JsonObject, path: string): void {
  const names = list(owner.capabilities, `${path}.capabilities`, 0, Infinity)
  names.forEach((item, index) => {
    if (typeof item !== 'string') fail(`${path}.capabilities[${index}]`, 'expected a string')
  })
  owner.capabilities = names.filter((item): item is Capability =>
    CAPABILITIES.includes(item as Capability),
  )
}

function validateProfile(value: unknown, path: string): void {
  const profile = record(value, path)
  id(profile.id, `${path}.id`)
  text(profile.name, `${path}.name`, 80)
  oneOf(profile.kind, `${path}.kind`, PROFILE_KINDS)
  boolean(profile.correctionEnabled, `${path}.correctionEnabled`)
}

function validateOutput(value: unknown, path: string): void {
  const output = record(value, path)
  text(output.deviceId, `${path}.deviceId`, 256)
  text(output.name, `${path}.name`, 128)
  integer(output.sampleRateHz, `${path}.sampleRateHz`, 8_000, 384_000)
  integer(output.channels, `${path}.channels`, 1, 32)
}

/** `pointIndex` of `pointCount`, counted from 1. Returns the count. */
function validateProgress(owner: JsonObject, path: string): number {
  const count = integer(owner.pointCount, `${path}.pointCount`, 1, 64)
  integer(owner.pointIndex, `${path}.pointIndex`, 1, count)
  return count
}

function validateSurveyResume(value: unknown, path: string): void {
  const p = record(value, path)
  id(p.surveyId, `${path}.surveyId`)
  const pointCount = validateProgress(p, path)
  optional(p, 'capturedPointIds', path, (ids, at) =>
    list(ids, at, 0, pointCount).forEach((item, index) => id(item, `${at}[${index}]`)),
  )
  optional(p, 'active', path, boolean)
}

function validateSurveyStatus(value: unknown, path: string): void {
  const survey = record(value, path)
  id(survey.surveyId, `${path}.surveyId`)
  validateProgress(survey, path)
  oneOf(survey.role, `${path}.role`, ['phone_mic'] as const)
}

/** What map points and speakers share. A speaker id is at most 32 long. */
function validateMarker(value: unknown, path: string, idMax: number): JsonObject {
  const marker = record(value, path)
  id(marker.id, `${path}.id`, idMax)
  text(marker.label, `${path}.label`, 8)
  number(marker.xM, `${path}.xM`, 0, 1000)
  number(marker.yM, `${path}.yM`, 0, 1000)
  return marker
}

function validateMapPoint(value: unknown, path: string): void {
  const point = validateMarker(value, path, 64)
  oneOf(point.status, `${path}.status`, POINT_STATUSES)
  optional(point, 'uncertaintyRadiusM', path, within(0, 10))
}

function validateMap(value: unknown, path: string): void {
  const map = record(value, path)
  number(map.widthM, `${path}.widthM`, 0.1, 1000)
  number(map.heightM, `${path}.heightM`, 0.1, 1000)
  list(map.speakers, `${path}.speakers`, 0, 64).forEach((speaker, index) =>
    validateMarker(speaker, `${path}.speakers[${index}]`, 32),
  )
  const seat = record(map.seat, `${path}.seat`)
  number(seat.xM, `${path}.seat.xM`, 0, 1000)
  number(seat.yM, `${path}.seat.yM`, 0, 1000)
  list(map.points, `${path}.points`, 0, 64).forEach((point, index) =>
    validateMapPoint(point, `${path}.points[${index}]`),
  )
}

function validateRemoteActionValue(action: RemoteActionId, owner: JsonObject, at: string): void {
  if (VALUELESS_ACTIONS.includes(action)) {
    optional(owner, 'value', at, (_, path) => fail(path, 'must be absent for this action'))
    return
  }
  const path = `${at}.value`
  const v = record(owner.value, path)
  switch (action) {
    case 'choose_area':
      oneOf(v.area, `${path}.area`, ['seat', 'sofa'] as const)
      return
    case 'remove_spot':
      id(v.pointId, `${path}.pointId`)
      return
    case 'pick_target':
      id(v.targetId, `${path}.targetId`)
      return
    case 'fine_tune':
      number(v.bassDb, `${path}.bassDb`, -6, 6)
      number(v.trebleDb, `${path}.trebleDb`, -6, 6)
      return
    case 'set_addon':
      oneOf(v.addon, `${path}.addon`, ['night', 'dialogue'] as const)
      boolean(v.enabled, `${path}.enabled`)
      return
    case 'set_strength':
      oneOf(v.strength, `${path}.strength`, ['gentle', 'normal', 'strong'] as const)
      return
    case 'ab_select':
      oneOf(v.side, `${path}.side`, ['a', 'b'] as const)
      return
    case 'blind_answer':
      id(v.trialId, `${path}.trialId`)
      oneOf(v.answer, `${path}.answer`, ['x', 'y'] as const)
      return
    default:
      return
  }
}

/** Check a payload against the limits in docs/protocol/schema.json. */
export function validatePayload(type: MessageType, p: JsonObject): void {
  const path = 'payload'
  switch (type) {
    case 'hello':
      text(p.clientName, `${path}.clientName`, 64)
      text(p.clientVersion, `${path}.clientVersion`, 32)
      oneOf(p.platform, `${path}.platform`, PLATFORMS)
      validateCapabilities(p, path)
      return
    case 'hello_ack':
      text(p.serverName, `${path}.serverName`, 128)
      text(p.desktopName, `${path}.desktopName`, 128)
      if (p.protocolVersion !== PROTOCOL_VERSION)
        fail(`${path}.protocolVersion`, 'unsupported version')
      list(p.authMethods, `${path}.authMethods`, 1, 3).forEach((method, index) =>
        oneOf(method, `${path}.authMethods[${index}]`, AUTH_METHODS),
      )
      validateCapabilities(p, path)
      return
    case 'auth':
      if (oneOf(p.method, `${path}.method`, AUTH_METHODS) === 'pairing_code') {
        if (!/^[0-9]{6}$/.test(text(p.code, `${path}.code`, 6)))
          fail(`${path}.code`, 'expected six digits')
      } else {
        token(p.token, `${path}.token`)
      }
      optional(p, 'deviceName', path, upTo(64))
      return
    case 'pairing_commitment':
      hex32(p.commitment, `${path}.commitment`)
      return
    case 'pairing_nonce':
    case 'pairing_reveal':
      hex32(p.nonce, `${path}.nonce`)
      return
    case 'pairing_confirm':
      return
    case 'auth_ok': {
      token(p.sessionToken, `${path}.sessionToken`)
      optional(p, 'pairingToken', path, token)
      integer(p.expiresInSec, `${path}.expiresInSec`, 60, 86_400)
      const desktop = record(p.desktop, `${path}.desktop`)
      text(desktop.name, `${path}.desktop.name`, 128)
      text(desktop.appVersion, `${path}.desktop.appVersion`, 32)
      validateCapabilities(p, path)
      optional(p, 'resume', path, validateSurveyResume)
      return
    }
    case 'ack':
      id(p.replyTo, `${path}.replyTo`)
      text(p.requestType, `${path}.requestType`, 64)
      if (boolean(p.ok, `${path}.ok`) !== true) fail(`${path}.ok`, 'expected true')
      return
    case 'error':
      oneOf(p.code, `${path}.code`, ERROR_CODES)
      text(p.message, `${path}.message`, 300)
      boolean(p.retryable, `${path}.retryable`)
      optional(p, 'replyTo', path, id)
      optional(p, 'details', path, record)
      return
    case 'state':
      integer(p.seq, `${path}.seq`, 0, Number.MAX_SAFE_INTEGER)
      number(p.volume, `${path}.volume`, 0, 100)
      boolean(p.mute, `${path}.mute`)
      boolean(p.neutrafiEnabled, `${path}.neutrafiEnabled`)
      boolean(p.bypassed, `${path}.bypassed`)
      optional(p, 'processing', path, boolean)
      text(p.plays, `${path}.plays`, 80)
      optional(p, 'activeProfileId', path, id)
      list(p.profiles, `${path}.profiles`, 0, 128).forEach((profile, index) =>
        validateProfile(profile, `${path}.profiles[${index}]`),
      )
      optional(p, 'output', path, validateOutput)
      optional(p, 'outputs', path, (outputs, at) =>
        list(outputs, at, 0, 32).forEach((entry, index) =>
          validateOutput(entry, `${at}[${index}]`),
        ),
      )
      number(p.headroomDb, `${path}.headroomDb`, -24, 24)
      optional(p, 'survey', path, validateSurveyStatus)
      optional(p, 'updatedAt', path, upTo(40))
      optional(p, 'effectState', path, (state, at) => {
        if (!/^[a-z_]+$/.test(text(state, at, 32))) fail(at, 'expected a lowercase state code')
      })
      optional(p, 'effectMessage', path, upTo(300))
      return
    case 'set_volume':
      number(p.volume, `${path}.volume`, 0, 100)
      return
    case 'set_mute':
      boolean(p.mute, `${path}.mute`)
      return
    case 'set_neutrafi':
      boolean(p.enabled, `${path}.enabled`)
      return
    case 'bypass_hold':
    case 'bypass_release':
    case 'forget_device':
    case 'survey_leave':
      return
    case 'switch_profile':
      id(p.profileId, `${path}.profileId`)
      return
    case 'switch_output':
      text(p.deviceId, `${path}.deviceId`, 256)
      return
    case 'phone_log': {
      const log = text(p.text, `${path}.text`, MAX_LOG_BYTES)
      if (utf8Length(log) > MAX_LOG_BYTES)
        fail(`${path}.text`, `expected at most ${MAX_LOG_BYTES} bytes`)
      return
    }
    case 'survey_join':
      optional(p, 'surveyId', path, id)
      oneOf(p.role, `${path}.role`, ['phone_mic'] as const)
      return
    case 'position_guidance': {
      id(p.surveyId, `${path}.surveyId`)
      validateProgress(p, path)
      validateMapPoint(p.nextPoint, `${path}.nextPoint`)
      validateMap(p.map, `${path}.map`)
      const uncertainty = record(p.uncertainty, `${path}.uncertainty`)
      number(uncertainty.radiusM, `${path}.uncertainty.radiusM`, 0, 10)
      optional(uncertainty, 'improvedPct', `${path}.uncertainty`, within(-100, 100))
      const guidance = record(p.guidance, `${path}.guidance`)
      oneOf(guidance.action, `${path}.guidance.action`, GUIDANCE_ACTIONS)
      text(guidance.text, `${path}.guidance.text`, 160)
      optional(guidance, 'directionDeg', `${path}.guidance`, within(0, 360))
      optional(guidance, 'distanceM', `${path}.guidance`, within(0, 100))
      optional(p, 'level', path, (value, at) => {
        const level = record(value, at)
        number(level.dbfs, `${at}.dbfs`, -160, 12)
        number(level.snrDb, `${at}.snrDb`, 0, 120)
        boolean(level.clipping, `${at}.clipping`)
      })
      return
    }
    case 'capture_request':
      id(p.surveyId, `${path}.surveyId`)
      id(p.pointId, `${path}.pointId`)
      integer(p.durationMs, `${path}.durationMs`, 1_000, 30_000)
      if (p.sampleRateHz !== 48000) fail(`${path}.sampleRateHz`, 'expected 48000')
      if (p.channels !== 1) fail(`${path}.channels`, 'expected 1')
      if (p.encoding !== 'f32le') fail(`${path}.encoding`, 'expected f32le')
      integer(p.maxChunkBytes, `${path}.maxChunkBytes`, 4_096, 131_072)
      optional(p, 'outputRoute', path, (route, at) =>
        list(route, at, 1, 1024).forEach((channel, index) =>
          integer(channel, `${at}[${index}]`, 0, 1023),
        ),
      )
      return
    case 'capture_ready':
      id(p.surveyId, `${path}.surveyId`)
      id(p.pointId, `${path}.pointId`)
      optional(p, 'capturedAtMs', path, unixMs)
      return
    case 'capture_upload':
      id(p.surveyId, `${path}.surveyId`)
      id(p.pointId, `${path}.pointId`)
      integer(p.sequence, `${path}.sequence`, 0, 1_000_000)
      integer(p.sampleCount, `${path}.sampleCount`, 1, 32_768)
      text(p.pcmBase64, `${path}.pcmBase64`, 200_000)
      hex32(p.sha256, `${path}.sha256`)
      boolean(p.final, `${path}.final`)
      optional(p, 'capturedAtMs', path, unixMs)
      return
    case 'capture_result': {
      id(p.surveyId, `${path}.surveyId`)
      id(p.pointId, `${path}.pointId`)
      boolean(p.accepted, `${path}.accepted`)
      optional(p, 'reason', path, upTo(200))
      optional(p, 'warning', path, upTo(200))
      const metrics = record(p.metrics, `${path}.metrics`)
      number(metrics.snrDb, `${path}.metrics.snrDb`, 0, 120)
      number(metrics.driftMs, `${path}.metrics.driftMs`, -1000, 1000)
      optional(metrics, 'driftPpm', `${path}.metrics`, within(-10_000, 10_000))
      number(metrics.positionUncertaintyM, `${path}.metrics.positionUncertaintyM`, 0, 10)
      const uncertainty = record(p.uncertainty, `${path}.uncertainty`)
      number(uncertainty.beforeRadiusM, `${path}.uncertainty.beforeRadiusM`, 0, 10)
      number(uncertainty.afterRadiusM, `${path}.uncertainty.afterRadiusM`, 0, 10)
      number(uncertainty.improvedPct, `${path}.uncertainty.improvedPct`, -100, 100)
      optional(p, 'responsePreview', path, (points, at) =>
        list(points, at, 0, 64).forEach((point, index) => {
          const item = record(point, `${at}[${index}]`)
          number(item.frequencyHz, `${at}[${index}].frequencyHz`, 1, 100_000)
          number(item.splDb, `${at}[${index}].splDb`, -160, 160)
        }),
      )
      return
    }
    case 'remote_view': {
      id(p.surveyId, `${path}.surveyId`)
      integer(p.revision, `${path}.revision`, 0, Number.MAX_SAFE_INTEGER)
      const view = oneOf(p.view, `${path}.view`, REMOTE_VIEWS)
      const actions = list(p.actions, `${path}.actions`, 0, 16)
      actions.forEach((action, index) => oneOf(action, `${path}.actions[${index}]`, REMOTE_ACTIONS))
      if (new Set(actions).size !== actions.length)
        fail(`${path}.actions`, 'expected no repeated action')
      p.data = narrowRemoteViewData(view, record(p.data, `${path}.data`))
      return
    }
    case 'remote_action': {
      id(p.surveyId, `${path}.surveyId`)
      integer(p.revision, `${path}.revision`, 0, Number.MAX_SAFE_INTEGER)
      const action = oneOf(p.action, `${path}.action`, REMOTE_ACTIONS)
      validateRemoteActionValue(action, p, path)
      return
    }
    case 'mic_stream_request':
      id(p.surveyId, `${path}.surveyId`)
      integer(p.streamNo, `${path}.streamNo`, 1, 65535)
      oneOf(p.purpose, `${path}.purpose`, ['locate', 'level'] as const)
      if (p.sampleRateHz !== 48000) fail(`${path}.sampleRateHz`, 'expected 48000')
      if (p.encoding !== 'f32le') fail(`${path}.encoding`, 'expected f32le')
      integer(p.frameSamples, `${path}.frameSamples`, 480, 4800)
      integer(p.maxSeconds, `${path}.maxSeconds`, 1, 900)
      return
    case 'mic_stream_stop':
      id(p.surveyId, `${path}.surveyId`)
      integer(p.streamNo, `${path}.streamNo`, 1, 65535)
      optional(p, 'reason', path, upTo(64))
      return
    case 'position_update':
      id(p.surveyId, `${path}.surveyId`)
      number(p.xM, `${path}.xM`, 0, 1000)
      number(p.yM, `${path}.yM`, 0, 1000)
      number(p.uncertaintyM, `${path}.uncertaintyM`, 0, 100)
      oneOf(p.tracking, `${path}.tracking`, ['ok', 'searching', 'lost'] as const)
      boolean(p.still, `${path}.still`)
      optional(p, 'band', path, (band, at) => oneOf(band, at, ['a', 'b', 'c'] as const))
      return
    case 'motion_state':
      id(p.surveyId, `${path}.surveyId`)
      boolean(p.still, `${path}.still`)
      return
    case 'survey_ended':
      id(p.surveyId, `${path}.surveyId`)
      oneOf(p.reason, `${path}.reason`, SURVEY_END_REASONS)
      return
    default: {
      const exhaustive: never = type
      fail('type', `unknown message type ${String(exhaustive)}`)
    }
  }
}
