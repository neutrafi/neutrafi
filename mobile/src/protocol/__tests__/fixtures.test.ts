import fs from 'fs'
import path from 'path'
import Ajv2020 from 'ajv/dist/2020'
import addFormats from 'ajv-formats'

import { encodeMessage, parseMessage } from '../messages'
import type { MessageType } from '../types'

const ROOT = path.resolve(__dirname, '../../../..')
const EXAMPLES = path.join(ROOT, 'docs/protocol/examples')
const SCHEMA = path.join(ROOT, 'docs/protocol/schema.json')

function fixtureFiles(): string[] {
  return fs
    .readdirSync(EXAMPLES)
    .filter((file) => file.endsWith('.json'))
    .sort()
}

describe('NFRP v1 fixtures', () => {
  const schema = JSON.parse(fs.readFileSync(SCHEMA, 'utf8'))
  const ajv = new Ajv2020({ allErrors: true, strict: false })
  addFormats(ajv)
  const validate = ajv.compile(schema)

  test('schema and examples are present', () => {
    expect(fixtureFiles().length).toBeGreaterThanOrEqual(19)
  })

  test.each(fixtureFiles())('%s validates against schema.json', (file) => {
    const fixture = JSON.parse(fs.readFileSync(path.join(EXAMPLES, file), 'utf8'))
    const ok = validate(fixture)
    if (!ok) {
      throw new Error(`${file}: ${JSON.stringify(validate.errors, null, 2)}`)
    }
    expect(ok).toBe(true)
  })

  test.each(fixtureFiles())('%s round-trips through the typed client', (file) => {
    const text = fs.readFileSync(path.join(EXAMPLES, file), 'utf8')
    const parsed = parseMessage(text)
    const encoded = encodeMessage(parsed)
    expect(parseMessage(encoded)).toEqual(parsed)
    expect(JSON.parse(encoded)).toEqual(JSON.parse(text))
  })

  test('every v1 message type has a fixture', () => {
    const seen = new Set<MessageType>()
    for (const file of fixtureFiles()) {
      seen.add(parseMessage(fs.readFileSync(path.join(EXAMPLES, file), 'utf8')).type)
    }
    const expected: MessageType[] = [
      'ack',
      'auth',
      'auth_ok',
      'bypass_hold',
      'bypass_release',
      'forget_device',
      'capture_ready',
      'capture_request',
      'capture_result',
      'capture_upload',
      'error',
      'hello',
      'hello_ack',
      'mic_stream_request',
      'mic_stream_stop',
      'motion_state',
      'pairing_commitment',
      'pairing_confirm',
      'pairing_nonce',
      'pairing_reveal',
      'phone_log',
      'position_guidance',
      'position_update',
      'remote_action',
      'remote_view',
      'set_neutrafi',
      'set_mute',
      'set_volume',
      'state',
      'survey_ended',
      'survey_join',
      'survey_leave',
      'switch_output',
      'switch_profile',
    ]
    expect([...seen].sort()).toEqual([...expected].sort())
  })

  test('accepts and validates an optional desktop output route', () => {
    const fixture = JSON.parse(fs.readFileSync(path.join(EXAMPLES, 'capture_request.json'), 'utf8'))
    fixture.payload.outputRoute = [2, 3]
    expect(validate(fixture)).toBe(true)
    expect(parseMessage(JSON.stringify(fixture)).payload).toEqual(fixture.payload)
    fixture.payload.outputRoute = []
    expect(validate(fixture)).toBe(false)
    expect(() => parseMessage(JSON.stringify(fixture))).toThrow(/outputRoute/)
  })

  test('rejects a wrong protocol version and a bad envelope', () => {
    expect(() =>
      parseMessage(
        '{"protocol":"neutrafi.remote","version":2,"id":"c-1","type":"bypass_hold","payload":{}}',
      ),
    ).toThrow(/unsupported version/)
    expect(() =>
      parseMessage('{"protocol":"other","version":1,"id":"c-1","type":"bypass_hold","payload":{}}'),
    ).toThrow(/expected neutrafi.remote/)
    expect(() => parseMessage('not json')).toThrow(/invalid JSON/)
  })

  test('accepts and validates an optional state outputs list', () => {
    const fixture = JSON.parse(fs.readFileSync(path.join(EXAMPLES, 'state.json'), 'utf8'))
    const outputs = fixture.payload.outputs
    expect(Array.isArray(outputs)).toBe(true)
    expect(outputs.length).toBeLessThanOrEqual(32)
    expect(validate(fixture)).toBe(true)

    delete fixture.payload.outputs
    expect(validate(fixture)).toBe(true)
    expect(parseMessage(JSON.stringify(fixture)).payload).not.toHaveProperty('outputs')

    fixture.payload.outputs = Array.from({ length: 33 }, () => ({ ...outputs[0] }))
    expect(validate(fixture)).toBe(false)
    expect(() => parseMessage(JSON.stringify(fixture))).toThrow(/outputs/)
  })

  test('field limits match the cases shared with the desktop', () => {
    const wrong: string[] = []
    for (const line of fs.readFileSync(path.join(EXAMPLES, 'limits.jsonl'), 'utf8').split('\n')) {
      if (line === '') continue
      const limit = JSON.parse(line)
      const message = JSON.parse(fs.readFileSync(path.join(EXAMPLES, limit.file), 'utf8'))
      const last = limit.path.pop()
      const owner = limit.path.reduce((at: never, key: string | number) => at[key], message)
      if (limit.repeat) owner[last] = limit.repeat[0].repeat(limit.repeat[1])
      else if (limit.items) owner[last] = Array(limit.items[1]).fill(limit.items[0])
      else owner[last] = limit.value
      // The schema cannot express a few rules; the desktop and the phone do.
      if (!limit.beyondSchema && validate(message) !== limit.ok) wrong.push(`schema: ${line}`)
      let accepted = true
      try {
        parseMessage(JSON.stringify(message))
      } catch {
        accepted = false
      }
      if (accepted !== limit.ok) wrong.push(`phone: ${line}`)
    }
    expect(wrong).toEqual([])
  })

  test('phone_log requires text within the protocol limit', () => {
    const fixture = JSON.parse(fs.readFileSync(path.join(EXAMPLES, 'phone_log.json'), 'utf8'))
    expect(validate(fixture)).toBe(true)
    fixture.payload.text = ''
    expect(validate(fixture)).toBe(false)
    expect(() => parseMessage(JSON.stringify(fixture))).toThrow(/text/)
    fixture.payload.text = 'x'.repeat(131_073)
    expect(() => parseMessage(JSON.stringify(fixture))).toThrow(/text/)
  })

  test('switch_output requires a device id', () => {
    const fixture = JSON.parse(fs.readFileSync(path.join(EXAMPLES, 'switch_output.json'), 'utf8'))
    expect(validate(fixture)).toBe(true)
    fixture.payload.deviceId = ''
    expect(validate(fixture)).toBe(false)
    expect(() => parseMessage(JSON.stringify(fixture))).toThrow(/deviceId/)
  })

  test('rejects a malformed capture hash', () => {
    const fixture = JSON.parse(fs.readFileSync(path.join(EXAMPLES, 'capture_upload.json'), 'utf8'))
    fixture.payload.sha256 = 'ABC'
    expect(() => parseMessage(JSON.stringify(fixture))).toThrow(/sha256/)
  })
})
