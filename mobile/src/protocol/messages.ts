import { fail, id, record, text } from './checks'
import {
  PROTOCOL_NAME,
  PROTOCOL_VERSION,
  type ClientMessage,
  type CaptureRequest,
  type CaptureReadyMessage,
  type Message,
  type MessageType,
  type ServerEvent,
} from './types'
import { validatePayload } from './validatePayload'

/**
 * Parse and check one JSON message (or an already-parsed object). It accepts
 * and refuses what the desktop does: docs/protocol/examples/limits.jsonl.
 */
export function parseMessage(input: unknown): Message {
  let value: unknown = input
  if (typeof input === 'string') {
    try {
      value = JSON.parse(input)
    } catch (error) {
      fail('$', `invalid JSON: ${(error as Error).message}`)
    }
  }
  const envelope = record(value, '$')
  if (envelope.protocol !== PROTOCOL_NAME) {
    fail('protocol', `expected ${PROTOCOL_NAME}`)
  }
  if (envelope.version !== PROTOCOL_VERSION) {
    fail('version', `unsupported version ${String(envelope.version)}`)
  }
  id(envelope.id, 'id')
  const type = text(envelope.type, 'type', 64) as MessageType
  const payload = record(envelope.payload, 'payload')
  validatePayload(type, payload)
  return envelope as unknown as Message
}

/** Build the recording-started handshake message for one capture request. */
export function captureReadyMessage(
  messageId: string,
  request: Pick<CaptureRequest, 'surveyId' | 'pointId'>,
  capturedAtMs = Date.now(),
): CaptureReadyMessage {
  return makeMessage(messageId, 'capture_ready', {
    surveyId: request.surveyId,
    pointId: request.pointId,
    capturedAtMs,
  })
}

export function encodeMessage(message: Message): string {
  return JSON.stringify(message)
}

export function makeMessage<T extends MessageType>(
  messageId: string,
  type: T,
  payload: Extract<Message, { type: T }>['payload'],
): Extract<Message, { type: T }> {
  return {
    protocol: PROTOCOL_NAME,
    version: PROTOCOL_VERSION,
    id: messageId,
    type,
    payload,
  } as Extract<Message, { type: T }>
}

const CLIENT_TYPES: readonly ClientMessage['type'][] = [
  'hello',
  'auth',
  'pairing_nonce',
  'pairing_confirm',
  'set_volume',
  'set_mute',
  'set_neutrafi',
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
