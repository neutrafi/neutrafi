import { useCallback, useEffect, useState } from 'react'
import { makeMessage } from '../protocol/messages'
import { logError, logEvent } from '../log/eventLog'
import { ensureMicPermission } from '../protocol/audio'
import { buildUploadChunks, createCaptureBackend, type CaptureBackend } from '../protocol/capture'
import { demoPcm, pcmChunk } from '../protocol/pcm'
import { setKeepAwake } from '../protocol/native'
import { onAppBackground } from './foreground'
import { shouldAutoCapture } from './remoteSurvey'
import { MOCK_SURVEY_ID } from './appStateTypes'
import type { Dispatch, SetStateAction } from 'react'
import type { Phase, SurveyView, Tab } from './appStateTypes'
import type { RemoteSurveyEvent } from './remoteSurvey'
import type { RemoteSession } from '../protocol/session'
import type { CaptureRequest, CaptureResult, PositionGuidance, RemoteView } from '../protocol/types'

/** Engine and state values the survey capture flow reads or changes. */
export interface SurveyCaptureDeps {
  phase: Phase
  onlineRef: { current: boolean }
  session: RemoteSession
  nextId: (prefix: string) => string
  setSurveyView: Dispatch<SetStateAction<SurveyView>>
  captureCancelledRef: { current: boolean }
  setNotice: Dispatch<SetStateAction<string | null>>
  captureBackendRef: { current: CaptureBackend | null }
  setCaptureProgress: Dispatch<SetStateAction<number>>
  clearCaptureTimer: () => void
  captureTimerRef: { current: ReturnType<typeof setInterval> | null }
  captureRequest: CaptureRequest | null
  surveyView: SurveyView
  requestViewRef: { current: RemoteView | null }
  autoStartedRef: { current: CaptureRequest | null }
  uploadedPointRef: { current: string | null }
  captureProgress: number
  setGuidance: Dispatch<SetStateAction<PositionGuidance | null>>
  setCaptureResult: Dispatch<SetStateAction<CaptureResult | null>>
  setCaptureRequest: Dispatch<SetStateAction<CaptureRequest | null>>
  applyRemote: (event: RemoteSurveyEvent) => void
  setTabState: Dispatch<SetStateAction<Tab>>
  guidance: PositionGuidance | null
}

const MIC_NEEDED_TO_JOIN =
  'Microphone access is off, so this phone cannot join the survey. Turn it on in Settings, then join again.'
const MIC_NEEDED_TO_CAPTURE =
  'Microphone access is off, so this point was not captured. Turn it on in Settings.'
/** How long the phone waits for the desktop's first position guidance (a phone-side choice). */
export const DESKTOP_WAIT_MS = 30_000
export const DESKTOP_WAIT_TIMEOUT =
  'The desktop did not start the survey in 30 seconds. Join again when it is ready.'
const CAPTURE_STOPPED_IN_BACKGROUND =
  'The capture stopped because Neutrafi Remote went to the background. Join the survey again to continue.'

/** The survey capture flow: join, position guidance, recording and leaving. */
export function useSurveyCapture({
  phase,
  onlineRef,
  session,
  nextId,
  setSurveyView,
  captureCancelledRef,
  setNotice,
  captureBackendRef,
  setCaptureProgress,
  clearCaptureTimer,
  captureTimerRef,
  captureRequest,
  surveyView,
  requestViewRef,
  autoStartedRef,
  uploadedPointRef,
  captureProgress,
  setGuidance,
  setCaptureResult,
  setCaptureRequest,
  applyRemote,
  setTabState,
  guidance,
}: SurveyCaptureDeps) {
  /** Microphone access was refused, so the survey needs Settings (shows Open Settings). */
  const [micBlocked, setMicBlocked] = useState(false)

  const joinSurvey = useCallback(() => {
    if (phase !== 'ready' || !onlineRef.current) return
    void logEvent('info', 'survey.join.started')
    const sendJoin = () => {
      if (phase !== 'ready' || !onlineRef.current) return
      void logEvent('info', 'survey.join.finished')
      session.send(
        makeMessage(
          nextId('m'),
          'survey_join',
          session.mode === 'mock'
            ? { surveyId: MOCK_SURVEY_ID, role: 'phone_mic' }
            : { role: 'phone_mic' },
        ),
      )
      setSurveyView('position')
    }
    if (session.mode === 'mock') {
      sendJoin()
      return
    }
    // Joining needs the microphone: when it is refused, the phone does not join.
    void ensureMicPermission().then((granted) => {
      if (granted) {
        setMicBlocked(false)
        sendJoin()
        return
      }
      setMicBlocked(true)
      setNotice(MIC_NEEDED_TO_JOIN)
    })
  }, [nextId, phase, session, onlineRef, setNotice, setSurveyView])

  const uploadNetworkCapture = useCallback(
    async (request: CaptureRequest) => {
      captureCancelledRef.current = false
      if (!(await ensureMicPermission())) {
        setMicBlocked(true)
        setNotice(MIC_NEEDED_TO_CAPTURE)
        setSurveyView('position')
        return
      }
      setMicBlocked(false)
      if (captureCancelledRef.current || !onlineRef.current) return
      const backend = createCaptureBackend()
      captureBackendRef.current = backend
      setCaptureProgress(0)
      setSurveyView('capturing')
      clearCaptureTimer()
      const started = Date.now()
      void logEvent('info', 'survey.capture.started', `point=${request.pointId}`)
      captureTimerRef.current = setInterval(() => {
        const elapsed = Date.now() - started
        setCaptureProgress(Math.min(99, (elapsed / request.durationMs) * 100))
      }, 100)
      try {
        // Start the microphone first, then tell the desktop it may play. The
        // request duration already includes a margin for this round trip.
        const recording = backend.record(request.durationMs)
        session.captureReady(request)
        if (captureCancelledRef.current) {
          backend.cancel()
        }
        const samples = await recording
        clearCaptureTimer()
        captureBackendRef.current = null
        if (captureCancelledRef.current) return
        if (samples.length === 0) throw new Error('The microphone returned no audio.')
        const chunks = buildUploadChunks(samples, request.maxChunkBytes)
        for (const chunk of chunks) {
          if (captureCancelledRef.current || !onlineRef.current) return
          session.send(
            makeMessage(nextId('m'), 'capture_upload', {
              surveyId: request.surveyId,
              pointId: request.pointId,
              sequence: chunk.sequence,
              sampleCount: chunk.sampleCount,
              pcmBase64: chunk.pcmBase64,
              sha256: chunk.sha256,
              final: chunk.final,
              capturedAtMs: Date.now(),
            }),
          )
        }
        setCaptureProgress(100)
        void logEvent('info', 'survey.capture.finished', `point=${request.pointId}`)
      } catch (error) {
        if (!captureCancelledRef.current) void logError('survey.capture.failed', error)
        clearCaptureTimer()
        captureBackendRef.current = null
        if (captureCancelledRef.current) return
        setSurveyView('position')
        setCaptureProgress(0)
        setNotice(error instanceof Error ? error.message : 'The capture could not be recorded.')
      }
    },
    [
      captureBackendRef,
      captureCancelledRef,
      captureTimerRef,
      clearCaptureTimer,
      nextId,
      onlineRef,
      session,
      setCaptureProgress,
      setNotice,
      setSurveyView,
    ],
  )

  const startCapture = useCallback(
    (request: CaptureRequest) => {
      setCaptureProgress(0)
      clearCaptureTimer()
      if (session.mode === 'mock') {
        session.captureReady(request)
        setSurveyView('capturing')
        captureTimerRef.current = setInterval(
          () => {
            setCaptureProgress((value) => Math.min(100, value + 5))
          },
          Math.max(20, request.durationMs / 20),
        )
        return
      }
      void uploadNetworkCapture(request)
    },
    [
      captureTimerRef,
      clearCaptureTimer,
      session,
      setCaptureProgress,
      setSurveyView,
      uploadNetworkCapture,
    ],
  )

  const beginCapture = useCallback(() => {
    if (!captureRequest || surveyView !== 'position') return
    startCapture(captureRequest)
  }, [captureRequest, startCapture, surveyView])

  // While the desktop leads the measurement through `remote_view`, it decides
  // when to measure (automatic capture or its own Capture button), so each
  // `capture_request` that arrives then starts recording without a tap.
  useEffect(() => {
    const capture = {
      view: requestViewRef.current,
      request: captureRequest,
      capturing: surveyView === 'capturing',
      lastStarted: autoStartedRef.current,
    }
    if (!captureRequest || !shouldAutoCapture(capture)) return
    autoStartedRef.current = captureRequest
    startCapture(captureRequest)
  }, [captureRequest, startCapture, surveyView, autoStartedRef, requestViewRef])

  const uploadMockCapture = useCallback(() => {
    if (!captureRequest) return
    if (uploadedPointRef.current === captureRequest.pointId) return
    uploadedPointRef.current = captureRequest.pointId
    const chunks = 8
    for (let sequence = 0; sequence < chunks; sequence += 1) {
      const chunk = pcmChunk(demoPcm(48000, 100))
      session.send(
        makeMessage(nextId('m'), 'capture_upload', {
          surveyId: captureRequest.surveyId,
          pointId: captureRequest.pointId,
          sequence,
          sampleCount: chunk.sampleCount,
          pcmBase64: chunk.base64,
          sha256: chunk.sha256,
          final: sequence === chunks - 1,
          capturedAtMs: Date.now(),
        }),
      )
    }
  }, [captureRequest, nextId, session, uploadedPointRef])

  useEffect(() => {
    if (session.mode !== 'mock') return
    if (surveyView === 'capturing' && captureProgress >= 100) {
      clearCaptureTimer()
      uploadMockCapture()
    }
  }, [captureProgress, session.mode, surveyView, clearCaptureTimer, uploadMockCapture])

  const cancelCapture = useCallback(() => {
    clearCaptureTimer()
    captureCancelledRef.current = true
    captureBackendRef.current?.cancel()
    captureBackendRef.current = null
    setCaptureProgress(0)
    setSurveyView('position')
    if (session.mode === 'mock') session.requestCapture()
  }, [
    clearCaptureTimer,
    session,
    captureBackendRef,
    captureCancelledRef,
    setCaptureProgress,
    setSurveyView,
  ])

  const dismissSurvey = useCallback(() => {
    clearCaptureTimer()
    setSurveyView('idle')
    setGuidance(null)
    setCaptureResult(null)
    setCaptureRequest(null)
    applyRemote({ type: 'leave' })
    setTabState('home')
  }, [
    applyRemote,
    clearCaptureTimer,
    setCaptureRequest,
    setCaptureResult,
    setGuidance,
    setSurveyView,
    setTabState,
  ])

  const nextPoint = useCallback(() => {
    setCaptureResult(null)
    setCaptureProgress(0)
    session.nextPoint()
  }, [session, setCaptureProgress, setCaptureResult])

  const redoPoint = useCallback(() => {
    setCaptureResult(null)
    setCaptureProgress(0)
    session.redoPoint()
  }, [session, setCaptureProgress, setCaptureResult])

  const leaveSurvey = useCallback(() => {
    clearCaptureTimer()
    session.endSurvey('desktop_ended')
    setSurveyView('idle')
    setGuidance(null)
    setCaptureRequest(null)
    setCaptureResult(null)
    setCaptureProgress(0)
    applyRemote({ type: 'leave' })
    setTabState('home')
  }, [
    applyRemote,
    clearCaptureTimer,
    session,
    setCaptureProgress,
    setCaptureRequest,
    setCaptureResult,
    setGuidance,
    setSurveyView,
    setTabState,
  ])

  // Waiting for the desktop's guidance is not endless: after 30 s the phone
  // leaves the survey on the desktop and returns to the join screen with a reason.
  const waitingForDesktop = surveyView === 'position' && guidance === null
  useEffect(() => {
    if (!waitingForDesktop) return
    const timer = setTimeout(() => {
      clearCaptureTimer()
      session.endSurvey('desktop_ended')
      setSurveyView('idle')
      setCaptureRequest(null)
      setNotice(DESKTOP_WAIT_TIMEOUT)
    }, DESKTOP_WAIT_MS)
    return () => clearTimeout(timer)
  }, [waitingForDesktop, clearCaptureTimer, session, setCaptureRequest, setNotice, setSurveyView])

  // The screen stays awake while a sweep is recorded (D22); leaving the app turns it off.
  useEffect(() => {
    setKeepAwake(surveyView === 'capturing')
  }, [surveyView])
  useEffect(() => () => setKeepAwake(false), [])

  // A capture cannot finish in the background: stop it, leave the survey so the
  // desktop stops waiting for this point, and tell the person why.
  useEffect(() => {
    if (surveyView !== 'capturing') return
    return onAppBackground(() => {
      captureCancelledRef.current = true
      captureBackendRef.current?.cancel()
      captureBackendRef.current = null
      leaveSurvey()
      setNotice(CAPTURE_STOPPED_IN_BACKGROUND)
    })
  }, [surveyView, captureBackendRef, captureCancelledRef, leaveSurvey, setNotice])

  return {
    joinSurvey,
    beginCapture,
    cancelCapture,
    dismissSurvey,
    nextPoint,
    redoPoint,
    leaveSurvey,
    micBlocked,
  }
}
