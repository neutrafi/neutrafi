/**
 * Copy for the resume screen's phone status: whether the paired phone has
 * reconnected to a saved survey, where it continues, or why it could not.
 */
import type { RemoteSurveyStatus } from '@/types'

type PhoneResumeTone = 'live' | 'waiting' | 'warning'

export interface PhoneResumeNotice {
  tone: PhoneResumeTone
  text: string
}

/** Notice for a resumed survey, or null when the survey was not resumed. */
export function phoneResumeNotice(
  status: RemoteSurveyStatus | null | undefined,
): PhoneResumeNotice | null {
  const survey = status?.survey
  if (!survey?.resumed) return null
  if (survey.joinRejection) {
    return { tone: 'warning', text: `Phone not reconnected. ${survey.joinRejection}` }
  }
  if (survey.completed) {
    return survey.phoneJoined
      ? { tone: 'live', text: 'Phone reconnected. Every position is stored on this desktop.' }
      : {
          tone: 'live',
          text: 'Every position is stored on this desktop. To redo one, join again on your phone.',
        }
  }
  if (survey.phoneJoined) {
    return { tone: 'live', text: `Phone reconnected — continuing at position ${survey.pointIndex}` }
  }
  return { tone: 'waiting', text: 'Waiting for your phone to reconnect…' }
}

/**
 * Notice for a failed resume. A draft that never used a phone has no saved
 * link; that is not an error worth showing, so it yields null.
 */
export function resumeErrorNotice(error: unknown): PhoneResumeNotice | null {
  const code = errorField(error, 'code')
  if (code === 'remote.survey.link_unknown') return null
  const message = errorField(error, 'message') || 'The phone measurement could not be resumed.'
  return { tone: 'warning', text: `Phone not reconnected. ${message}` }
}

function errorField(error: unknown, field: 'code' | 'message'): string {
  if (error instanceof Error && field === 'message') return error.message
  if (typeof error === 'object' && error !== null && field in error) {
    const value = (error as Record<string, unknown>)[field]
    return typeof value === 'string' ? value : ''
  }
  return ''
}
