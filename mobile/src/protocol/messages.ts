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
  type ServerEvent,
} from './types';

type JsonObject = Record<string, unknown>;

export class ProtocolParseError extends Error {
  constructor(
    readonly path: string,
    message: string,
  ) {
    super(`${path}: ${message}`);
    this.name = 'ProtocolParseError';
  }
}

function fail(path: string, message: string): never {
  throw new ProtocolParseError(path, message);
}

function isRecord(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function record(value: unknown, path: string): JsonObject {
  if (!isRecord(value)) fail(path, 'expected an object');
  return value;
}

function stringValue(value: unknown, path: string): string {
  if (typeof value !== 'string' || value.length === 0) fail(path, 'expected a non-empty string');
  return value;
}

function optionalString(value: unknown, path: string): string | undefined {
  if (value === undefined || value === null) return undefined;
  return stringValue(value, path);
}

function numberValue(value: unknown, path: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) fail(path, 'expected a finite number');
  return value;
}

function integerValue(value: unknown, path: string): number {
  const n = numberValue(value, path);
  if (!Number.isInteger(n)) fail(path, 'expected an integer');
  return n;
}

function booleanValue(value: unknown, path: string): boolean {
  if (typeof value !== 'boolean') fail(path, 'expected a boolean');
  return value;
}

function arrayValue(value: unknown, path: string): unknown[] {
  if (!Array.isArray(value)) fail(path, 'expected an array');
  return value;
}

function enumValue<T extends string>(value: unknown, path: string, allowed: readonly T[]): T {
  if (typeof value !== 'string' || !allowed.includes(value as T)) {
    fail(path, `expected one of ${allowed.join(', ')}`);
  }
  return value as T;
}

function optionalRecord(value: unknown, path: string): JsonObject | undefined {
  if (value === undefined || value === null) return undefined;
  return record(value, path);
}

const PLATFORMS: readonly Platform[] = ['ios', 'android', 'other'];
const CAPABILITIES: readonly Capability[] = ['control', 'survey_mic'];
const AUTH_METHODS: readonly AuthMethod[] = ['pairing_token', 'pairing_code', 'session_token'];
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
  'internal',
];
const PROFILE_KINDS = ['speaker', 'headphone', 'none'] as const;
const POINT_STATUSES = ['pending', 'current', 'captured'] as const;
const GUIDANCE_ACTIONS = ['move', 'hold', 'wait', 'done'] as const;
const SURVEY_END_REASONS = ['completed', 'cancelled', 'desktop_ended'] as const;

function validateCapabilities(value: unknown, path: string): void {
  arrayValue(value, path).forEach((item, index) => enumValue(item, `${path}[${index}]`, CAPABILITIES));
}

function validateProfile(value: unknown, path: string): void {
  const profile = record(value, path);
  stringValue(profile.id, `${path}.id`);
  stringValue(profile.name, `${path}.name`);
  enumValue(profile.kind, `${path}.kind`, PROFILE_KINDS);
  booleanValue(profile.correctionEnabled, `${path}.correctionEnabled`);
}

function validateOutput(value: unknown, path: string): void {
  const output = record(value, path);
  stringValue(output.deviceId, `${path}.deviceId`);
  stringValue(output.name, `${path}.name`);
  integerValue(output.sampleRateHz, `${path}.sampleRateHz`);
  integerValue(output.channels, `${path}.channels`);
}

function validateSurveyResume(value: unknown, path: string): void {
  const p = record(value, path);
  stringValue(p.surveyId, `${path}.surveyId`);
  const pointCount = integerValue(p.pointCount, `${path}.pointCount`);
  const pointIndex = integerValue(p.pointIndex, `${path}.pointIndex`);
  if (pointCount < 1 || pointCount > 64) fail(`${path}.pointCount`, 'expected 1..64');
  if (pointIndex < 1 || pointIndex > pointCount) fail(`${path}.pointIndex`, 'expected 1..pointCount');
  if (p.capturedPointIds !== undefined) {
    arrayValue(p.capturedPointIds, `${path}.capturedPointIds`).forEach((id, index) =>
      stringValue(id, `${path}.capturedPointIds[${index}]`),
    );
  }
  if (p.active !== undefined) booleanValue(p.active, `${path}.active`);
}

function validateSurveyStatus(value: unknown, path: string): void {
  const survey = record(value, path);
  stringValue(survey.surveyId, `${path}.surveyId`);
  integerValue(survey.pointIndex, `${path}.pointIndex`);
  integerValue(survey.pointCount, `${path}.pointCount`);
  enumValue(survey.role, `${path}.role`, ['phone_mic'] as const);
}

function validateMapPoint(value: unknown, path: string): void {
  const point = record(value, path);
  stringValue(point.id, `${path}.id`);
  stringValue(point.label, `${path}.label`);
  numberValue(point.xM, `${path}.xM`);
  numberValue(point.yM, `${path}.yM`);
  enumValue(point.status, `${path}.status`, POINT_STATUSES);
  if (point.uncertaintyRadiusM !== undefined) numberValue(point.uncertaintyRadiusM, `${path}.uncertaintyRadiusM`);
}

function validateMap(value: unknown, path: string): void {
  const map = record(value, path);
  numberValue(map.widthM, `${path}.widthM`);
  numberValue(map.heightM, `${path}.heightM`);
  arrayValue(map.speakers, `${path}.speakers`).forEach((speaker, index) => {
    const item = record(speaker, `${path}.speakers[${index}]`);
    stringValue(item.id, `${path}.speakers[${index}].id`);
    stringValue(item.label, `${path}.speakers[${index}].label`);
    numberValue(item.xM, `${path}.speakers[${index}].xM`);
    numberValue(item.yM, `${path}.speakers[${index}].yM`);
  });
  const seat = record(map.seat, `${path}.seat`);
  numberValue(seat.xM, `${path}.seat.xM`);
  numberValue(seat.yM, `${path}.seat.yM`);
  arrayValue(map.points, `${path}.points`).forEach((point, index) => validateMapPoint(point, `${path}.points[${index}]`));
}

function validatePayload(type: MessageType, payload: unknown): void {
  const path = 'payload';
  switch (type) {
    case 'hello': {
      const p = record(payload, path);
      stringValue(p.clientName, `${path}.clientName`);
      stringValue(p.clientVersion, `${path}.clientVersion`);
      enumValue(p.platform, `${path}.platform`, PLATFORMS);
      validateCapabilities(p.capabilities, `${path}.capabilities`);
      return;
    }
    case 'hello_ack': {
      const p = record(payload, path);
      stringValue(p.serverName, `${path}.serverName`);
      stringValue(p.desktopName, `${path}.desktopName`);
      if (p.protocolVersion !== PROTOCOL_VERSION) fail(`${path}.protocolVersion`, 'unsupported version');
      arrayValue(p.authMethods, `${path}.authMethods`).forEach((method, index) =>
        enumValue(method, `${path}.authMethods[${index}]`, AUTH_METHODS),
      );
      validateCapabilities(p.capabilities, `${path}.capabilities`);
      return;
    }
    case 'auth': {
      const p = record(payload, path);
      const method = enumValue(p.method, `${path}.method`, AUTH_METHODS);
      if (method === 'pairing_code') {
        const code = stringValue(p.code, `${path}.code`);
        if (!/^[0-9]{6}$/.test(code)) fail(`${path}.code`, 'expected six digits');
      } else {
        stringValue(p.token, `${path}.token`);
      }
      optionalString(p.deviceName, `${path}.deviceName`);
      return;
    }
    case 'auth_ok': {
      const p = record(payload, path);
      stringValue(p.sessionToken, `${path}.sessionToken`);
      optionalString(p.pairingToken, `${path}.pairingToken`);
      integerValue(p.expiresInSec, `${path}.expiresInSec`);
      const desktop = record(p.desktop, `${path}.desktop`);
      stringValue(desktop.name, `${path}.desktop.name`);
      stringValue(desktop.appVersion, `${path}.desktop.appVersion`);
      validateCapabilities(p.capabilities, `${path}.capabilities`);
      if (p.resume !== undefined) validateSurveyResume(p.resume, `${path}.resume`);
      return;
    }
    case 'ack': {
      const p = record(payload, path);
      stringValue(p.replyTo, `${path}.replyTo`);
      stringValue(p.requestType, `${path}.requestType`);
      if (booleanValue(p.ok, `${path}.ok`) !== true) fail(`${path}.ok`, 'expected true');
      return;
    }
    case 'error': {
      const p = record(payload, path);
      enumValue(p.code, `${path}.code`, ERROR_CODES);
      stringValue(p.message, `${path}.message`);
      booleanValue(p.retryable, `${path}.retryable`);
      optionalString(p.replyTo, `${path}.replyTo`);
      optionalRecord(p.details, `${path}.details`);
      return;
    }
    case 'state': {
      const p = record(payload, path);
      integerValue(p.seq, `${path}.seq`);
      numberValue(p.volume, `${path}.volume`);
      booleanValue(p.mute, `${path}.mute`);
      booleanValue(p.correctionEnabled, `${path}.correctionEnabled`);
      booleanValue(p.bypassed, `${path}.bypassed`);
      optionalString(p.activeProfileId, `${path}.activeProfileId`);
      arrayValue(p.profiles, `${path}.profiles`).forEach((profile, index) =>
        validateProfile(profile, `${path}.profiles[${index}]`),
      );
      const output = optionalRecord(p.output, `${path}.output`);
      if (output) validateOutput(output, `${path}.output`);
      numberValue(p.headroomDb, `${path}.headroomDb`);
      const survey = optionalRecord(p.survey, `${path}.survey`);
      if (survey) validateSurveyStatus(survey, `${path}.survey`);
      optionalString(p.updatedAt, `${path}.updatedAt`);
      return;
    }
    case 'set_volume': {
      const p = record(payload, path);
      numberValue(p.volume, `${path}.volume`);
      return;
    }
    case 'set_mute': {
      const p = record(payload, path);
      booleanValue(p.mute, `${path}.mute`);
      return;
    }
    case 'set_correction': {
      const p = record(payload, path);
      booleanValue(p.enabled, `${path}.enabled`);
      return;
    }
    case 'bypass_hold':
    case 'bypass_release':
      record(payload, path);
      return;
    case 'switch_profile': {
      const p = record(payload, path);
      stringValue(p.profileId, `${path}.profileId`);
      return;
    }
    case 'survey_join': {
      const p = record(payload, path);
      optionalString(p.surveyId, `${path}.surveyId`);
      enumValue(p.role, `${path}.role`, ['phone_mic'] as const);
      return;
    }
    case 'position_guidance': {
      const p = record(payload, path);
      stringValue(p.surveyId, `${path}.surveyId`);
      integerValue(p.pointIndex, `${path}.pointIndex`);
      integerValue(p.pointCount, `${path}.pointCount`);
      validateMapPoint(p.nextPoint, `${path}.nextPoint`);
      validateMap(p.map, `${path}.map`);
      const uncertainty = record(p.uncertainty, `${path}.uncertainty`);
      numberValue(uncertainty.radiusM, `${path}.uncertainty.radiusM`);
      if (uncertainty.improvedPct !== undefined) numberValue(uncertainty.improvedPct, `${path}.uncertainty.improvedPct`);
      const guidance = record(p.guidance, `${path}.guidance`);
      enumValue(guidance.action, `${path}.guidance.action`, GUIDANCE_ACTIONS);
      stringValue(guidance.text, `${path}.guidance.text`);
      if (guidance.directionDeg !== undefined) numberValue(guidance.directionDeg, `${path}.guidance.directionDeg`);
      if (guidance.distanceM !== undefined) numberValue(guidance.distanceM, `${path}.guidance.distanceM`);
      const level = optionalRecord(p.level, `${path}.level`);
      if (level) {
        numberValue(level.dbfs, `${path}.level.dbfs`);
        numberValue(level.snrDb, `${path}.level.snrDb`);
        booleanValue(level.clipping, `${path}.level.clipping`);
      }
      return;
    }
    case 'capture_request': {
      const p = record(payload, path);
      stringValue(p.surveyId, `${path}.surveyId`);
      stringValue(p.pointId, `${path}.pointId`);
      integerValue(p.durationMs, `${path}.durationMs`);
      if (p.sampleRateHz !== 48000) fail(`${path}.sampleRateHz`, 'expected 48000');
      if (p.channels !== 1) fail(`${path}.channels`, 'expected 1');
      if (p.encoding !== 'f32le') fail(`${path}.encoding`, 'expected f32le');
      integerValue(p.maxChunkBytes, `${path}.maxChunkBytes`);
      if (p.outputRoute !== undefined) {
        const route = arrayValue(p.outputRoute, `${path}.outputRoute`);
        if (route.length < 1 || route.length > 1024) fail(`${path}.outputRoute`, 'expected 1 to 1024 channels');
        route.forEach((channel, index) => {
          const value = integerValue(channel, `${path}.outputRoute[${index}]`);
          if (value < 0 || value >= 1024) fail(`${path}.outputRoute[${index}]`, 'expected channel 0 to 1023');
        });
      }
      return;
    }
    case 'capture_ready': {
      const p = record(payload, path);
      stringValue(p.surveyId, `${path}.surveyId`);
      stringValue(p.pointId, `${path}.pointId`);
      if (p.capturedAtMs !== undefined) integerValue(p.capturedAtMs, `${path}.capturedAtMs`);
      return;
    }
    case 'capture_upload': {
      const p = record(payload, path);
      stringValue(p.surveyId, `${path}.surveyId`);
      stringValue(p.pointId, `${path}.pointId`);
      integerValue(p.sequence, `${path}.sequence`);
      integerValue(p.sampleCount, `${path}.sampleCount`);
      stringValue(p.pcmBase64, `${path}.pcmBase64`);
      const sha = stringValue(p.sha256, `${path}.sha256`);
      if (!/^[0-9a-f]{64}$/.test(sha)) fail(`${path}.sha256`, 'expected 64 lowercase hex characters');
      booleanValue(p.final, `${path}.final`);
      if (p.capturedAtMs !== undefined) integerValue(p.capturedAtMs, `${path}.capturedAtMs`);
      return;
    }
    case 'capture_result': {
      const p = record(payload, path);
      stringValue(p.surveyId, `${path}.surveyId`);
      stringValue(p.pointId, `${path}.pointId`);
      booleanValue(p.accepted, `${path}.accepted`);
      optionalString(p.reason, `${path}.reason`);
      optionalString(p.warning, `${path}.warning`);
      const metrics = record(p.metrics, `${path}.metrics`);
      numberValue(metrics.snrDb, `${path}.metrics.snrDb`);
      numberValue(metrics.driftMs, `${path}.metrics.driftMs`);
      if (metrics.driftPpm !== undefined) numberValue(metrics.driftPpm, `${path}.metrics.driftPpm`);
      numberValue(metrics.positionUncertaintyM, `${path}.metrics.positionUncertaintyM`);
      const uncertainty = record(p.uncertainty, `${path}.uncertainty`);
      numberValue(uncertainty.beforeRadiusM, `${path}.uncertainty.beforeRadiusM`);
      numberValue(uncertainty.afterRadiusM, `${path}.uncertainty.afterRadiusM`);
      numberValue(uncertainty.improvedPct, `${path}.uncertainty.improvedPct`);
      if (p.responsePreview !== undefined) {
        arrayValue(p.responsePreview, `${path}.responsePreview`).forEach((point, index) => {
          const item = record(point, `${path}.responsePreview[${index}]`);
          numberValue(item.frequencyHz, `${path}.responsePreview[${index}].frequencyHz`);
          numberValue(item.splDb, `${path}.responsePreview[${index}].splDb`);
        });
      }
      return;
    }
    case 'survey_ended': {
      const p = record(payload, path);
      stringValue(p.surveyId, `${path}.surveyId`);
      enumValue(p.reason, `${path}.reason`, SURVEY_END_REASONS);
      return;
    }
    default: {
      const exhaustive: never = type;
      fail('type', `unknown message type ${String(exhaustive)}`);
    }
  }
}

/**
 * Parse and shape-check one JSON message (or an already-parsed object).
 * Field-level schema validation is covered by the AJV fixture suite.
 */
export function parseMessage(input: unknown): Message {
  let value: unknown = input;
  if (typeof input === 'string') {
    try {
      value = JSON.parse(input);
    } catch (error) {
      throw new ProtocolParseError('$', `invalid JSON: ${(error as Error).message}`);
    }
  }
  const envelope = record(value, '$');
  if (envelope.protocol !== PROTOCOL_NAME) {
    fail('protocol', `expected ${PROTOCOL_NAME}`);
  }
  if (envelope.version !== PROTOCOL_VERSION) {
    fail('version', `unsupported version ${String(envelope.version)}`);
  }
  const id = stringValue(envelope.id, 'id');
  if (id.length > 64) fail('id', 'expected at most 64 characters');
  const type = stringValue(envelope.type, 'type') as MessageType;
  const payload = record(envelope.payload, 'payload');
  validatePayload(type, payload);
  return envelope as unknown as Message;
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
  return JSON.stringify(message);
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
  } as Extract<Message, { type: T }>;
}

const CLIENT_TYPES: readonly ClientMessage['type'][] = [
  'hello',
  'auth',
  'set_volume',
  'set_mute',
  'set_correction',
  'bypass_hold',
  'bypass_release',
  'switch_profile',
  'survey_join',
  'capture_ready',
  'capture_upload',
];

export function isClientMessage(message: Message): message is ClientMessage {
  return (CLIENT_TYPES as readonly string[]).includes(message.type);
}

export function isServerEvent(message: Message): message is ServerEvent {
  return !isClientMessage(message);
}
