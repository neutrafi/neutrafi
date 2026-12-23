import { useEffect, useRef, useState, type MutableRefObject } from 'react'
import * as api from '@/lib/api'
import type { SurveyEngine } from '@/lib/survey'
import { savedDraftId } from '@/lib/survey/storage'
import type { RemoteSurveyStatus } from '@/types'

/** How often the joined phone's state is read while the session runs. */
const PHONE_POLL_MS = 1_000

/** Only a kept draft may be offered to the phone again; a finished or discarded one may not. */
const stopSurvey = (draftId: string) => api.remoteSurveyStop(savedDraftId() === draftId)

export interface PhoneSurveyStart {
  draftId: string
  name: string
  pointCount: number
  outputRoute: [number, number]
}

/**
 * Make the wizard's phone state follow the survey: a joined phone is
 * `paired`, one that left is `failed` until it rejoins. Returns `none-yet`
 * while no phone has joined since the wizard started.
 */
export function followPhone(
  engine: Pick<SurveyEngine, 'getState' | 'pairPhone' | 'failPhone' | 'setSetup'>,
  status: Pick<RemoteSurveyStatus, 'phoneConnected'> & {
    remote: Pick<RemoteSurveyStatus['remote'], 'connectedDeviceIds'>
  },
): 'joined' | 'left' | 'none-yet' {
  const phone = engine.getState().phone
  if (status.phoneConnected) {
    if (phone !== 'paired') engine.pairPhone()
    // With a second phone connected, the status does not say which one records.
    const [phoneId, second] = status.remote.connectedDeviceIds
    if (phoneId && !second && phoneId !== engine.getState().draft.setup.phoneId) {
      engine.setSetup({ phoneId })
    }
    return 'joined'
  }
  if (phone === 'paired' || phone === 'failed') {
    if (phone === 'paired') engine.failPhone()
    return 'left'
  }
  return 'none-yet'
}

/**
 * The desktop's phone survey for a wizard that uses the phone as its mic.
 *
 * While `active`, the survey runs: Remote is turned on, a survey is started
 * unless one is already running (a resumed one, say), and its status is read
 * every second and handed to `onStatus`. Leaving `active` keeps the survey, so
 * stepping back to Setup or closing the pairing sheet does not end it;
 * `finished` or unmounting does. `before` is awaited first, so a resume
 * attempt settles before a new survey is started.
 */
export function usePhoneSurveySession(
  active: boolean,
  finished: boolean,
  start: PhoneSurveyStart,
  onStatus: (status: RemoteSurveyStatus) => void,
  before?: MutableRefObject<Promise<unknown> | null>,
): string | null {
  const [error, setError] = useState<string | null>(null)
  const startRef = useRef(start)
  const onStatusRef = useRef(onStatus)
  const usedRef = useRef(false)
  const leftRef = useRef(false)
  useEffect(() => {
    startRef.current = start
    onStatusRef.current = onStatus
  })

  useEffect(() => {
    if (!active) return
    let cancelled = false
    let timer: number | undefined
    const report = (status: RemoteSurveyStatus) => {
      if (!cancelled) onStatusRef.current(status)
    }
    const poll = () =>
      api
        .remoteSurveyStatus()
        .then(report)
        .catch(() => {
          // A missed poll keeps the last phone state.
        })
    const ensure = async () => {
      await before?.current?.catch(() => undefined)
      if (cancelled) return
      let status = await api.remoteSurveyStatus()
      if (!status.remote.enabled) await api.remoteEnable()
      if (!status.active) {
        const { name, pointCount, outputRoute, draftId } = startRef.current
        status = await api.remoteSurveyStart(name, pointCount, outputRoute, draftId)
      }
      if (leftRef.current) {
        // The wizard was left while the survey was starting.
        await stopSurvey(startRef.current.draftId)
        return
      }
      usedRef.current = true
      if (cancelled) return
      setError(null)
      report(status)
      timer = window.setInterval(() => void poll(), PHONE_POLL_MS)
    }
    ensure().catch((startError: unknown) => {
      if (!cancelled)
        setError(startError instanceof Error ? startError.message : String(startError))
    })
    return () => {
      cancelled = true
      if (timer !== undefined) window.clearInterval(timer)
    }
  }, [active, before, start.draftId])

  useEffect(() => {
    if (!finished || !usedRef.current) return
    usedRef.current = false
    void stopSurvey(startRef.current.draftId).catch(() => undefined)
  }, [finished])

  useEffect(() => {
    leftRef.current = false
    return () => {
      leftRef.current = true
      if (usedRef.current) void stopSurvey(startRef.current.draftId).catch(() => undefined)
    }
  }, [])

  return error
}
