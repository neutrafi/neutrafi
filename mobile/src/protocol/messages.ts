import { narrowRemoteViewData } from './remoteViewData'
import {
  PROTOCOL_NAME,
  PROTOCOL_VERSION,
  type AuthMethod,
  type Capability,
  type ClientMessage,
  type ErrorCode,
  type CaptureRequest,
  type CaptureReadyMessage,
  type Message,
  type MessageType,
  type Platform,
  type RemoteActionId,
  type RemoteViewId,
  type ServerEvent,
} from './types'

type JsonObject = Record<string, unknown>

class ProtocolParseError extends Error {
  constructor(
    readonly path: string,
    message: string,
  ) {
    super(`${path}: ${message}`)
    this.name = 'ProtocolParseError'
  }
}

function fail(path: string, message: string): never {
  throw new ProtocolParseError(path, message)
}

function isRecord(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function record(value: unknown, path: string): JsonObject {
  if (!isRecord(value)) fail(path, 'expected an object')
  return value
}

function stringValue(value: unknown, path: string): string {
  if (typeof value !== 'string' || value.length === 0) fail(path, 'expected a non-empty string')
  return value
}

function optionalString(value: unknown, path: string): string | undefined {
  if (value === undefined || value === null) return undefined
  return stringValue(value, path)
}

function numberValue(value: unknown, path: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) fail(path, 'expected a finite number')
  return value
}

function integerValue(value: unknown, path: string): number {
  const n = numberValue(value, path)
  if (!Number.isInteger(n)) fail(path, 'expected an integer')
  return n
}

function booleanValue(value: unknown, path: string): boolean {
  if (typeof value !== 'boolean') fail(path, 'expected a boolean')
  return value
}

function arrayValue(value: unknown, path: string): unknown[] {
  if (!Array.isArray(value)) fail(path, 'expected an array')
  return value
}

function enumValue<T extends string>(value: unknown, path: string, allowed: readonly T[]): T {
  if (typeof value !== 'string' || !allowed.includes(value as T)) {
    fail(path, `expected one of ${allowed.join(', ')}`)
  }
  return value as T
}

function optionalRecord(value: unknown, path: string): JsonObject | undefined {
  if (value === undefined || value === null) return undefined
  return record(value, path)
}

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

/**
 * Capability lists drop names this build does not know (v1.3, §5.3); every
 * entry must still be a string. All other enums stay strict.
 */
function validateCapabilities(owner: JsonObject, path: string): void {
  const list = arrayValue(owner.capabilities, `${path}.capabilities`)
  list.forEach((item, index) => {
    if (typeof item !== 'string') fail(`${path}.capabilities[${index}]`, 'expected a string')
  })
  owner.capabilities = list.filter((item): item is Capability =>
    CAPABILITIES.includes(item as Capability),
  )
}

function validateProfile(value: unknown, path: string): void {
  const profile = record(value, path)
  stringValue(profile.id, `${path}.id`)
  stringValue(profile.name, `${path}.name`)
  enumValue(profile.kind, `${path}.kind`, PROFILE_KINDS)
  booleanValue(profile.correctionEnabled, `${path}.correctionEnabled`)
}

function validateOutput(value: unknown, path: string): void {
  const output = record(value, path)
  stringValue(output.deviceId, `${path}.deviceId`)
  stringValue(output.name, `${path}.name`)
  integerValue(output.sampleRateHz, `${path}.sampleRateHz`)
  integerValue(output.channels, `${path}.channels`)
}

function validateSurveyResume(value: unknown, path: string): void {
  const p = record(value, path)
  stringValue(p.surveyId, `${path}.surveyId`)
  const pointCount = integerValue(p.pointCount, `${path}.pointCount`)
  const pointIndex = integerValue(p.pointIndex, `${path}.pointIndex`)
  if (pointCount < 1 || pointCount > 64) fail(`${path}.pointCount`, 'expected 1..64')
  if (pointIndex < 1 || pointIndex > pointCount)
    fail(`${path}.pointIndex`, 'expected 1..pointCount')
  if (p.capturedPointIds !== undefined) {
    arrayValue(p.capturedPointIds, `${path}.capturedPointIds`).forEach((id, index) =>
      stringValue(id, `${path}.capturedPointIds[${index}]`),
    )
  }
  if (p.active !== undefined) booleanValue(p.active, `${path}.active`)
}

function validateSurveyStatus(value: unknown, path: string): void {
  const survey = record(value, path)
  stringValue(survey.surveyId, `${path}.surveyId`)
  integerValue(survey.pointIndex, `${path}.pointIndex`)
  integerValue(survey.pointCount, `${path}.pointCount`)
  enumValue(survey.role, `${path}.role`, ['phone_mic'] as const)
}

function validateMapPoint(value: unknown, path: string): void {
  const point = record(value, path)
  stringValue(point.id, `${path}.id`)
  stringValue(point.label, `${path}.label`)
  numberValue(point.xM, `${path}.xM`)
  numberValue(point.yM, `${path}.yM`)
  enumValue(point.status, `${path}.status`, POINT_STATUSES)
  if (point.uncertaintyRadiusM !== undefined)
    numberValue(point.uncertaintyRadiusM, `${path}.uncertaintyRadiusM`)
}

function validateMap(value: unknown, path: string): void {
  const map = record(value, path)
  numberValue(map.widthM, `${path}.widthM`)
  numberValue(map.heightM, `${path}.heightM`)
  arrayValue(map.speakers, `${path}.speakers`).forEach((speaker, index) => {
    const item = record(speaker, `${path}.speakers[${index}]`)
    stringValue(item.id, `${path}.speakers[${index}].id`)
    stringValue(item.label, `${path}.speakers[${index}].label`)
    numberValue(item.xM, `${path}.speakers[${index}].xM`)
    numberValue(item.yM, `${path}.speakers[${index}].yM`)
  })
  const seat = record(map.seat, `${path}.seat`)
  numberValue(seat.xM, `${path}.seat.xM`)
  numberValue(seat.yM, `${path}.seat.yM`)
  arrayValue(map.points, `${path}.points`).forEach((point, index) =>
    validateMapPoint(point, `${path}.points[${index}]`),
  )
}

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

function rangedNumber(value: unknown, path: string, min: number, max: number): number {
  const n = numberValue(value, path)
  if (n < min || n > max) fail(path, `expected ${min} to ${max}`)
  return n
}

function rangedInteger(value: unknown, path: string, min: number, max: number): number {
  const n = integerValue(value, path)
  if (n < min || n > max) fail(path, `expected ${min} to ${max}`)
  return n
}

function validateRemoteActionValue(action: RemoteActionId, value: unknown, path: string): void {
  if (VALUELESS_ACTIONS.includes(action)) {
    if (value !== undefined) fail(path, 'must be absent for this action')
    return
  }
  const v = record(value, path)
  switch (action) {
    case 'choose_area':
      enumValue(v.area, `${path}.area`, ['seat', 'sofa'] as const)
      return
    case 'remove_spot':
      stringValue(v.pointId, `${path}.pointId`)
      return
    case 'pick_target':
      stringValue(v.targetId, `${path}.targetId`)
      return
    case 'fine_tune':
      rangedNumber(v.bassDb, `${path}.bassDb`, -6, 6)
      rangedNumber(v.trebleDb, `${path}.trebleDb`, -6, 6)
      return
    case 'set_addon':
      enumValue(v.addon, `${path}.addon`, ['night', 'dialogue'] as const)
      booleanValue(v.enabled, `${path}.enabled`)
      return
    case 'set_strength':
      enumValue(v.strength, `${path}.strength`, ['gentle', 'normal', 'strong'] as const)
      return
    case 'ab_select':
      enumValue(v.side, `${path}.side`, ['a', 'b'] as const)
      return
    case 'blind_answer':
      stringValue(v.trialId, `${path}.trialId`)
      enumValue(v.answer, `${path}.answer`, ['x', 'y'] as const)
      return
    default:
      return
  }
}

function validatePayload(type: MessageType, payload: unknown): void {
  const path = 'payload'
  switch (type) {
    case 'hello': {
      const p = record(payload, path)
      stringValue(p.clientName, `${path}.clientName`)
      stringValue(p.clientVersion, `${path}.clientVersion`)
      enumValue(p.platform, `${path}.platform`, PLATFORMS)
      validateCapabilities(p, path)
      return
    }
    case 'hello_ack': {
      const p = record(payload, path)
      stringValue(p.serverName, `${path}.serverName`)
      stringValue(p.desktopName, `${path}.desktopName`)
      if (p.protocolVersion !== PROTOCOL_VERSION)
        fail(`${path}.protocolVersion`, 'unsupported version')
      arrayValue(p.authMethods, `${path}.authMethods`).forEach((method, index) =>
        enumValue(method, `${path}.authMethods[${index}]`, AUTH_METHODS),
      )
      validateCapabilities(p, path)
      return
    }
    case 'auth': {
      const p = record(payload, path)
      const method = enumValue(p.method, `${path}.method`, AUTH_METHODS)
      if (method === 'pairing_code') {
        const code = stringValue(p.code, `${path}.code`)
        if (!/^[0-9]{6}$/.test(code)) fail(`${path}.code`, 'expected six digits')
      } else {
        stringValue(p.token, `${path}.token`)
      }
      optionalString(p.deviceName, `${path}.deviceName`)
      return
    }
    case 'auth_ok': {
      const p = record(payload, path)
      stringValue(p.sessionToken, `${path}.sessionToken`)
      optionalString(p.pairingToken, `${path}.pairingToken`)
      integerValue(p.expiresInSec, `${path}.expiresInSec`)
      const desktop = record(p.desktop, `${path}.desktop`)
      stringValue(desktop.name, `${path}.desktop.name`)
      stringValue(desktop.appVersion, `${path}.desktop.appVersion`)
      validateCapabilities(p, path)
      if (p.resume !== undefined) validateSurveyResume(p.resume, `${path}.resume`)
      return
    }
    case 'ack': {
      const p = record(payload, path)
      stringValue(p.replyTo, `${path}.replyTo`)
      stringValue(p.requestType, `${path}.requestType`)
      if (booleanValue(p.ok, `${path}.ok`) !== true) fail(`${path}.ok`, 'expected true')
      return
    }
    case 'error': {
      const p = record(payload, path)
      enumValue(p.code, `${path}.code`, ERROR_CODES)
      stringValue(p.message, `${path}.message`)
      booleanValue(p.retryable, `${path}.retryable`)
      optionalString(p.replyTo, `${path}.replyTo`)
      optionalRecord(p.details, `${path}.details`)
      return
    }
    case 'state': {
      const p = record(payload, path)
      integerValue(p.seq, `${path}.seq`)
      numberValue(p.volume, `${path}.volume`)
      booleanValue(p.mute, `${path}.mute`)
      booleanValue(p.correctionEnabled, `${path}.correctionEnabled`)
      booleanValue(p.bypassed, `${path}.bypassed`)
      optionalString(p.activeProfileId, `${path}.activeProfileId`)
      arrayValue(p.profiles, `${path}.profiles`).forEach((profile, index) =>
        validateProfile(profile, `${path}.profiles[${index}]`),
      )
      const output = optionalRecord(p.output, `${path}.output`)
      if (output) validateOutput(output, `${path}.output`)
      if (p.outputs !== undefined) {
        const outputs = arrayValue(p.outputs, `${path}.outputs`)
        if (outputs.length > 32) fail(`${path}.outputs`, 'expected at most 32 outputs')
        outputs.forEach((entry, index) => validateOutput(entry, `${path}.outputs[${index}]`))
      }
      numberValue(p.headroomDb, `${path}.headroomDb`)
      const survey = optionalRecord(p.survey, `${path}.survey`)
      if (survey) validateSurveyStatus(survey, `${path}.survey`)
      optionalString(p.updatedAt, `${path}.updatedAt`)
      optionalString(p.effectState, `${path}.effectState`)
      optionalString(p.effectMessage, `${path}.effectMessage`)
      if (p.effectMessage !== undefined && String(p.effectMessage).length > 300)
        fail(`${path}.effectMessage`, 'expected at most 300 characters')
      return
    }
    case 'set_volume': {
      const p = record(payload, path)
      numberValue(p.volume, `${path}.volume`)
      return
    }
    case 'set_mute': {
      const p = record(payload, path)
      booleanValue(p.mute, `${path}.mute`)
      return
    }
    case 'set_correction': {
      const p = record(payload, path)
      booleanValue(p.enabled, `${path}.enabled`)
      return
    }
    case 'bypass_hold':
    case 'bypass_release':
    case 'forget_device':
      record(payload, path)
      return
    case 'switch_profile': {
      const p = record(payload, path)
      stringValue(p.profileId, `${path}.profileId`)
      return
    }
    case 'switch_output': {
      const p = record(payload, path)
      const deviceId = stringValue(p.deviceId, `${path}.deviceId`)
      if (deviceId.length > 256) fail(`${path}.deviceId`, 'expected at most 256 characters')
      return
    }
    case 'phone_log': {
      const p = record(payload, path)
      const text = stringValue(p.text, `${path}.text`)
      if (text.length === 0) fail(`${path}.text`, 'expected at least 1 character')
      // Readers enforce the 131072-byte limit; JS length is a cheap first check.
      if (text.length > 131_072) fail(`${path}.text`, 'expected at most 131072 bytes')
      return
    }
    case 'survey_join': {
      const p = record(payload, path)
      optionalString(p.surveyId, `${path}.surveyId`)
      enumValue(p.role, `${path}.role`, ['phone_mic'] as const)
      return
    }
    case 'survey_leave':
      record(payload, path)
      return
    case 'position_guidance': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      integerValue(p.pointIndex, `${path}.pointIndex`)
      integerValue(p.pointCount, `${path}.pointCount`)
      validateMapPoint(p.nextPoint, `${path}.nextPoint`)
      validateMap(p.map, `${path}.map`)
      const uncertainty = record(p.uncertainty, `${path}.uncertainty`)
      numberValue(uncertainty.radiusM, `${path}.uncertainty.radiusM`)
      if (uncertainty.improvedPct !== undefined)
        numberValue(uncertainty.improvedPct, `${path}.uncertainty.improvedPct`)
      const guidance = record(p.guidance, `${path}.guidance`)
      enumValue(guidance.action, `${path}.guidance.action`, GUIDANCE_ACTIONS)
      stringValue(guidance.text, `${path}.guidance.text`)
      if (guidance.directionDeg !== undefined)
        numberValue(guidance.directionDeg, `${path}.guidance.directionDeg`)
      if (guidance.distanceM !== undefined)
        numberValue(guidance.distanceM, `${path}.guidance.distanceM`)
      const level = optionalRecord(p.level, `${path}.level`)
      if (level) {
        numberValue(level.dbfs, `${path}.level.dbfs`)
        numberValue(level.snrDb, `${path}.level.snrDb`)
        booleanValue(level.clipping, `${path}.level.clipping`)
      }
      return
    }
    case 'capture_request': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      stringValue(p.pointId, `${path}.pointId`)
      integerValue(p.durationMs, `${path}.durationMs`)
      if (p.sampleRateHz !== 48000) fail(`${path}.sampleRateHz`, 'expected 48000')
      if (p.channels !== 1) fail(`${path}.channels`, 'expected 1')
      if (p.encoding !== 'f32le') fail(`${path}.encoding`, 'expected f32le')
      integerValue(p.maxChunkBytes, `${path}.maxChunkBytes`)
      if (p.outputRoute !== undefined) {
        const route = arrayValue(p.outputRoute, `${path}.outputRoute`)
        if (route.length < 1 || route.length > 1024)
          fail(`${path}.outputRoute`, 'expected 1 to 1024 channels')
        route.forEach((channel, index) => {
          const value = integerValue(channel, `${path}.outputRoute[${index}]`)
          if (value < 0 || value >= 1024)
            fail(`${path}.outputRoute[${index}]`, 'expected channel 0 to 1023')
        })
      }
      return
    }
    case 'capture_ready': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      stringValue(p.pointId, `${path}.pointId`)
      if (p.capturedAtMs !== undefined) integerValue(p.capturedAtMs, `${path}.capturedAtMs`)
      return
    }
    case 'capture_upload': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      stringValue(p.pointId, `${path}.pointId`)
      integerValue(p.sequence, `${path}.sequence`)
      integerValue(p.sampleCount, `${path}.sampleCount`)
      stringValue(p.pcmBase64, `${path}.pcmBase64`)
      const sha = stringValue(p.sha256, `${path}.sha256`)
      if (!/^[0-9a-f]{64}$/.test(sha))
        fail(`${path}.sha256`, 'expected 64 lowercase hex characters')
      booleanValue(p.final, `${path}.final`)
      if (p.capturedAtMs !== undefined) integerValue(p.capturedAtMs, `${path}.capturedAtMs`)
      return
    }
    case 'capture_result': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      stringValue(p.pointId, `${path}.pointId`)
      booleanValue(p.accepted, `${path}.accepted`)
      optionalString(p.reason, `${path}.reason`)
      optionalString(p.warning, `${path}.warning`)
      const metrics = record(p.metrics, `${path}.metrics`)
      numberValue(metrics.snrDb, `${path}.metrics.snrDb`)
      numberValue(metrics.driftMs, `${path}.metrics.driftMs`)
      if (metrics.driftPpm !== undefined) numberValue(metrics.driftPpm, `${path}.metrics.driftPpm`)
      numberValue(metrics.positionUncertaintyM, `${path}.metrics.positionUncertaintyM`)
      const uncertainty = record(p.uncertainty, `${path}.uncertainty`)
      numberValue(uncertainty.beforeRadiusM, `${path}.uncertainty.beforeRadiusM`)
      numberValue(uncertainty.afterRadiusM, `${path}.uncertainty.afterRadiusM`)
      numberValue(uncertainty.improvedPct, `${path}.uncertainty.improvedPct`)
      if (p.responsePreview !== undefined) {
        arrayValue(p.responsePreview, `${path}.responsePreview`).forEach((point, index) => {
          const item = record(point, `${path}.responsePreview[${index}]`)
          numberValue(item.frequencyHz, `${path}.responsePreview[${index}].frequencyHz`)
          numberValue(item.splDb, `${path}.responsePreview[${index}].splDb`)
        })
      }
      return
    }
    case 'remote_view': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      rangedInteger(p.revision, `${path}.revision`, 0, Number.MAX_SAFE_INTEGER)
      const view = enumValue(p.view, `${path}.view`, REMOTE_VIEWS)
      const actions = arrayValue(p.actions, `${path}.actions`)
      if (actions.length > 16) fail(`${path}.actions`, 'expected at most 16 actions')
      actions.forEach((action, index) =>
        enumValue(action, `${path}.actions[${index}]`, REMOTE_ACTIONS),
      )
      if (new Set(actions).size !== actions.length)
        fail(`${path}.actions`, 'expected no repeated action')
      p.data = narrowRemoteViewData(view, record(p.data, `${path}.data`))
      return
    }
    case 'remote_action': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      rangedInteger(p.revision, `${path}.revision`, 0, Number.MAX_SAFE_INTEGER)
      const action = enumValue(p.action, `${path}.action`, REMOTE_ACTIONS)
      validateRemoteActionValue(action, p.value, `${path}.value`)
      return
    }
    case 'mic_stream_request': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      rangedInteger(p.streamNo, `${path}.streamNo`, 1, 65535)
      enumValue(p.purpose, `${path}.purpose`, ['locate', 'level'] as const)
      if (p.sampleRateHz !== 48000) fail(`${path}.sampleRateHz`, 'expected 48000')
      if (p.encoding !== 'f32le') fail(`${path}.encoding`, 'expected f32le')
      rangedInteger(p.frameSamples, `${path}.frameSamples`, 480, 4800)
      rangedInteger(p.maxSeconds, `${path}.maxSeconds`, 1, 900)
      return
    }
    case 'mic_stream_stop': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      rangedInteger(p.streamNo, `${path}.streamNo`, 1, 65535)
      if (p.reason !== undefined) {
        const reason = stringValue(p.reason, `${path}.reason`)
        if (reason.length > 64) fail(`${path}.reason`, 'expected at most 64 characters')
      }
      return
    }
    case 'position_update': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      rangedNumber(p.xM, `${path}.xM`, 0, 1000)
      rangedNumber(p.yM, `${path}.yM`, 0, 1000)
      rangedNumber(p.uncertaintyM, `${path}.uncertaintyM`, 0, 100)
      enumValue(p.tracking, `${path}.tracking`, ['ok', 'searching', 'lost'] as const)
      booleanValue(p.still, `${path}.still`)
      if (p.band !== undefined) enumValue(p.band, `${path}.band`, ['a', 'b', 'c'] as const)
      return
    }
    case 'motion_state': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      booleanValue(p.still, `${path}.still`)
      return
    }
    case 'survey_ended': {
      const p = record(payload, path)
      stringValue(p.surveyId, `${path}.surveyId`)
      enumValue(p.reason, `${path}.reason`, SURVEY_END_REASONS)
      return
    }
    default: {
      const exhaustive: never = type
      fail('type', `unknown message type ${String(exhaustive)}`)
    }
  }
}

/**
 * Parse and shape-check one JSON message (or an already-parsed object).
 * Field-level schema validation is covered by the AJV fixture suite.
 */
export function parseMessage(input: unknown): Message {
  let value: unknown = input
  if (typeof input === 'string') {
    try {
      value = JSON.parse(input)
    } catch (error) {
      throw new ProtocolParseError('$', `invalid JSON: ${(error as Error).message}`)
    }
  }
  const envelope = record(value, '$')
  if (envelope.protocol !== PROTOCOL_NAME) {
    fail('protocol', `expected ${PROTOCOL_NAME}`)
  }
  if (envelope.version !== PROTOCOL_VERSION) {
    fail('version', `unsupported version ${String(envelope.version)}`)
  }
  const id = stringValue(envelope.id, 'id')
  if (id.length > 64) fail('id', 'expected at most 64 characters')
  const type = stringValue(envelope.type, 'type') as MessageType
  const payload = record(envelope.payload, 'payload')
  validatePayload(type, payload)
  return envelope as unknown as Message
}

/** Build the recording-started handshake message for one capture request. */
export function captureReadyMessage(
  id: string,
  request: Pick<CaptureRequest, 'surveyId' | 'pointId'>,
  capturedAtMs = Date.now(),
): CaptureReadyMessage {
  return makeMessage(id, 'capture_ready', {
    surveyId: request.surveyId,
    pointId: request.pointId,
    capturedAtMs,
  })
}

export function encodeMessage(message: Message): string {
  return JSON.stringify(message)
}

export function makeMessage<T extends MessageType>(
  id: string,
  type: T,
  payload: Extract<Message, { type: T }>['payload'],
): Extract<Message, { type: T }> {
  return {
    protocol: PROTOCOL_NAME,
    version: PROTOCOL_VERSION,
    id,
    type,
    payload,
  } as Extract<Message, { type: T }>
}

const CLIENT_TYPES: readonly ClientMessage['type'][] = [
  'hello',
  'auth',
  'set_volume',
  'set_mute',
  'set_correction',
  'bypass_hold',
  'bypass_release',
  'forget_device',
  'switch_profile',
  'switch_output',
  'phone_log',
  'survey_join',
  'survey_leave',
  'capture_ready',
  'capture_upload',
  'remote_action',
  'mic_stream_stop',
  'motion_state',
]

export function isClientMessage(message: Message): message is ClientMessage {
  return (CLIENT_TYPES as readonly string[]).includes(message.type)
}

export function isServerEvent(message: Message): message is ServerEvent {
  // mic_stream_stop travels both ways (v1.3).
  return message.type === 'mic_stream_stop' || !isClientMessage(message)
}
