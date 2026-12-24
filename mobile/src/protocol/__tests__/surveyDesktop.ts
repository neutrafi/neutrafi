import { readFileSync } from 'fs'
import { join } from 'path'

import { makeMessage, parseMessage } from '../messages'
import type { Message } from '../types'

const GUIDANCE = join(__dirname, '../../../../docs/protocol/examples/position_guidance.json')

/** What a desktop answers when it lets the phone, which sent `sent`, join `surveyId` (§7.1). */
export function joinAnswer(sent: Message[], surveyId = 'srv_1'): Message[] {
  const request = sent.filter((message) => message.type === 'survey_join').at(-1)
  if (!request) throw new Error('This phone did not ask to join.')
  const guidance = parseMessage(readFileSync(GUIDANCE, 'utf8'))
  if (guidance.type !== 'position_guidance') throw new Error('The example is not guidance.')
  return [
    makeMessage('s-join', 'ack', { replyTo: request.id, requestType: 'survey_join', ok: true }),
    { ...guidance, payload: { ...guidance.payload, surveyId } },
  ]
}
