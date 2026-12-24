import { useCallback, useEffect, useState } from 'react'
import { captureReadyMessage, makeMessage } from '../protocol/messages'
import { logError, logEvent } from '../log/eventLog'
import { ensureMicPermission } from '../protocol/audio'
import { buildUploadChunks, createCaptureBackend, type CaptureBackend } from '../protocol/capture'
import { demoPcm, pcmChunk } from '../protocol/pcm'
import { setKeepAwake } from '../protocol/native'
import { inBackground, onAppBackground, onAppForeground } from './foreground'
import { shouldAutoCapture } from './remoteSurvey'
import { MOCK_SURVEY_ID } from './appStateTypes'
import type { Dispatch, SetStateAction } from 'react'
import type { Phase, SurveyView, Tab } from './appStateTypes'
import type { RemoteSession } from '../protocol/session'
import type {
  CaptureRequest,
  CaptureResult,
  ClientMessage,
  PositionGuidance,
  RemoteView,
  RemoteViewId,
} from '../protocol/types'

/** Engine and state values the survey capture flow reads or changes. */
export interface SurveyCaptureDeps {
  phase: Phase
  onlineRef: { current: boolean }
  session: RemoteSession
  nextId: (prefix: string) => string
  setSurveyView: Dispatch<SetStateAction<SurveyView>>
  setNotice: Dispatch<SetStateAction<string | null>>
  /** The running recording; another value means the one that finishes was cancelled. */
  captureBackendRef: { current: CaptureBackend | null }
  captureMessagesRef: { current: Set<string> }
  joinIdRef: { current: string | null }
  setCaptureProgress: Dispatch<SetStateAction<number>>
  clearCaptureTimer: () => void
  stopRecording: () => void
  resetSurvey: () => void
  captureTimerRef: { current: ReturnType<typeof setInterval> | null }
  captureRequest: CaptureRequest | null
  surveyView: SurveyView
  /** The step the desktop shows on this phone, if any. */
  remoteViewId: RemoteViewId | null
  requestViewRef: { current: RemoteView | null }
  autoStartedRef: { current: CaptureRequest | null }
  uploadedPointRef: { current: string | null }
  captureProgress: number
  setCaptureResult: Dispatch<SetStateAction<CaptureResult | null>>
  setTabState: Dispatch<SetStateAction<Tab>>
  guidance: PositionGuidance | null
}

const MIC_NEEDED_TO_JOIN =
  'Microphone access is off, so this phone cannot join the survey. Turn it on in Settings, then join again.'
const MIC_NEEDED_TO_CAPTURE =
  'Microphone access is off, so this spot was not measured. Turn it on in Settings, then join the survey again.'
/** How long the phone waits for the desktop's first position guidance (a phone-side choice). */
const DESKTOP_WAIT_MS = 30_000
const DESKTOP_WAIT_TIMEOUT =
  'The desktop did not start the survey in 30 seconds. Join again when it is ready.'
const CAPTURE_CANCELLED = 'You cancelled this measurement. Join the survey again to continue.'
const CAPTURE_STOPPED_IN_BACKGROUND =
  'The capture stopped because Neutrafi Remote went to the background. Join the survey again to continue.'
const LOCATING_STOPPED_IN_BACKGROUND =
  'The microphone stopped because Neutrafi Remote went to the background. Keep the app open, then go on.'

/** The survey capture flow: join, position guidance, recording and leaving. */
export function useSurveyCapture({
  phase,
  onlineRef,
  session,
  nextId,
  setSurveyView,
  setNotice,
  captureBackendRef,
  captureMessagesRef,
  joinIdRef,
  setCaptureProgress,
  clearCaptureTimer,
  stopRecording,
  resetSurvey,
  captureTimerRef,
  captureRequest,
  surveyView,
  remoteViewId,
  requestViewRef,
  autoStartedRef,
  uploadedPointRef,
  captureProgress,
  setCaptureResult,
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
      // A late message of the survey this phone left must not hide the new one.
      resetSurvey()
      const id = nextId('m')
      joinIdRef.current = id
      session.send(
        makeMessage(
          id,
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
  }, [joinIdRef, nextId, phase, session, onlineRef, resetSurvey, setNotice, setSurveyView])

  const dismissSurvey = useCallback(() => {
    resetSurvey()
    setTabState('home')
  }, [resetSurvey, setTabState])

  const leaveSurvey = useCallback(() => {
    session.endSurvey('desktop_ended')
    dismissSurvey()
  }, [dismissSurvey, session])

  /** A capture cannot run in the background: leave, so the desktop stops waiting, and say why. */
  const leaveInBackground = useCallback(() => {
    leaveSurvey()
    setNotice(CAPTURE_STOPPED_IN_BACKGROUND)
  }, [leaveSurvey, setNotice])

  const uploadNetworkCapture = useCallback(
    async (request: CaptureRequest) => {
      if (inBackground()) {
        leaveInBackground()
        return
      }
      // In place before the permission prompt, so a cancel during it counts.
      const backend = createCaptureBackend()
      captureBackendRef.current = backend
      const running = () => captureBackendRef.current === backend && onlineRef.current
      const granted = await ensureMicPermission()
      if (!running()) return
      if (!granted) {
        // The desktop waits for this recording, so tell it that none will come.
        session.endSurvey('desktop_ended')
        resetSurvey()
        setMicBlocked(true)
        setNotice(MIC_NEEDED_TO_CAPTURE)
        return
      }
      setMicBlocked(false)
      setSurveyView('capturing')
      const started = Date.now()
      void logEvent('info', 'survey.capture.started', `point=${request.pointId}`)
      captureTimerRef.current = setInterval(() => {
        const elapsed = Date.now() - started
        setCaptureProgress(Math.min(99, (elapsed / request.durationMs) * 100))
      }, 100)
      const send = (message: ClientMessage) => {
        captureMessagesRef.current.add(message.id)
        session.send(message)
      }
      try {
        // Start the microphone first, then tell the desktop it may play. The
        // request duration already includes a margin for this round trip.
        const recording = backend.record(request.durationMs)
        send(captureReadyMessage(nextId('m'), request))
        const samples = await recording
        if (!running()) return
        clearCaptureTimer()
        if (samples.length === 0) throw new Error('The microphone returned no audio.')
        const chunks = buildUploadChunks(samples, request.maxChunkBytes)
        for (const chunk of chunks) {
          if (!running()) return
          send(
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
        captureBackendRef.current = null
        setCaptureProgress(100)
        void logEvent('info', 'survey.capture.finished', `point=${request.pointId}`)
      } catch (error) {
        if (!running()) return
        void logError('survey.capture.failed', error)
        // The desktop's sweep is lost, so it must not wait for this recording.
        session.endSurvey('desktop_ended')
        resetSurvey()
        setNotice(error instanceof Error ? error.message : 'The capture could not be recorded.')
      }
    },
    [
      captureBackendRef,
      captureMessagesRef,
      captureTimerRef,
      clearCaptureTimer,
      leaveInBackground,
      nextId,
      onlineRef,
      resetSurvey,
      session,
      setCaptureProgress,
      setNotice,
      setSurveyView,
    ],
  )

  const startCapture = useCallback(
    (request: CaptureRequest) => {
      stopRecording()
      if (session.mode === 'mock') {
        session.send(captureReadyMessage(nextId('m'), request))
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
      nextId,
      session,
      setCaptureProgress,
      setSurveyView,
      stopRecording,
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
    if (session.mode === 'mock') {
      stopRecording()
      setSurveyView('position')
      session.requestCapture()
      return
    }
    // The desktop is playing this sweep and waits for it, so it must know.
    session.endSurvey('desktop_ended')
    resetSurvey()
    setNotice(CAPTURE_CANCELLED)
  }, [resetSurvey, session, setNotice, setSurveyView, stopRecording])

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

  // Waiting for the desktop's guidance is not endless: after 30 s the phone
  // leaves the survey on the desktop and returns to the join screen with a reason.
  const waitingForDesktop = surveyView === 'position' && guidance === null
  useEffect(() => {
    if (!waitingForDesktop) return
    const timer = setTimeout(() => {
      session.endSurvey('desktop_ended')
      resetSurvey()
      setNotice(DESKTOP_WAIT_TIMEOUT)
    }, DESKTOP_WAIT_MS)
    return () => clearTimeout(timer)
  }, [waitingForDesktop, resetSurvey, session, setNotice])

  // The screen stays awake while the joined survey can still locate or measure (D22): a
  // phone that locks between two spots goes to the background and loses the survey. The
  // last measurement is the check in the Apply step, just before `done`.
  const measuring = surveyView !== 'idle' && surveyView !== 'ended' && remoteViewId !== 'done'
  useEffect(() => {
    if (!measuring) return
    setKeepAwake(true)
    const stopBackground = onAppBackground(() => setKeepAwake(false))
    const stopForeground = onAppForeground(() => setKeepAwake(true))
    return () => {
      stopBackground()
      stopForeground()
      setKeepAwake(false)
    }
  }, [measuring])

  // Android gives silence to an app in the background and iOS suspends it, so a
  // live stream would tell the desktop that the clicks are not heard.
  useEffect(
    () =>
      onAppBackground(() => {
        if (session.interruptMicStream()) setNotice(LOCATING_STOPPED_IN_BACKGROUND)
      }),
    [session, setNotice],
  )

  useEffect(() => {
    if (surveyView !== 'capturing') return
    return onAppBackground(leaveInBackground)
  }, [surveyView, leaveInBackground])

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
