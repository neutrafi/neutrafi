import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useReducer,
  useRef,
  useState,
} from 'react'
import * as SecureStore from 'expo-secure-store'
import { Platform } from 'react-native'
import type { CaptureBackend } from '../protocol/capture'
import { isPairingRefused, isPairingRefusedCode } from '../protocol/client'
import { plainErrorText } from '../protocol/errorText'
import { makeMessage } from '../protocol/messages'
import { assertLocalHost } from '../protocol/pairing'
import { phoneName } from '../protocol/deviceName'
import { resumeNotice, shouldRecordPoint } from '../protocol/resume'
import type { PairOptions, RemoteSession } from '../protocol/session'
import { createSession } from '../protocol/session'
import { useSurveyCapture } from './useSurveyCapture'
import {
  eventLogTailForSend,
  logError,
  logEvent,
  registerSecret,
  startEventLog,
} from '../log/eventLog'
import { onAppForeground } from './foreground'
import type { ReconnectResult } from './reconnect'
import { Reconnector } from './reconnect'
import type {
  Capability,
  CaptureRequest,
  CaptureResult,
  PositionGuidance,
  RemoteAction,
  RemoteView,
  ServerEvent,
  State,
  SurveyResume,
} from '../protocol/types'
import type { RemoteSurveyEvent } from './remoteSurvey'
import { initialRemoteSurvey, remoteSurveyReducer } from './remoteSurvey'
import type {
  AppContextValue,
  ConnectionState,
  PairResult,
  Phase,
  SurveyView,
  Tab,
} from './appStateTypes'
import {
  DEMO_KEY,
  DESKTOP_KEY,
  FORGOTTEN_REASON,
  HOST_KEY,
  PIN_KEY,
  PORT_KEY,
  SESSION_KEY,
  TOKEN_KEY,
} from './appStateTypes'

const AppContext = createContext<AppContextValue | null>(null)

export function AppStateProvider({
  children,
  session: injectedSession,
}: {
  children: React.ReactNode
  /** Test seam: inject a session over a fake transport. */
  session?: RemoteSession
}) {
  const [session] = useState<RemoteSession>(() => injectedSession ?? createSession())
  const captureBackendRef = useRef<CaptureBackend | null>(null)

  const [phase, setPhase] = useState<Phase>('boot')
  const [online, setOnline] = useState(false)
  const onlineRef = useRef(false)
  const [reconnecting, setReconnecting] = useState(false)
  const pairedRef = useRef(false)
  const pairingGenerationRef = useRef(0)
  const markOnline = useCallback((next: boolean) => {
    onlineRef.current = next
    setOnline(next)
  }, [])
  const reconnectAttemptRef = useRef<() => Promise<ReconnectResult>>(async () => 'stopped')
  // Set when the link drops, so the next good connection is logged as reconnected.
  const droppedRef = useRef(false)
  const [retryAt, setRetryAt] = useState<number | null>(null)
  const [reconnector] = useState(
    // eslint-disable-next-line react-hooks/refs -- Reconnector invokes attempt from events, not during render
    () =>
      new Reconnector(
        () => reconnectAttemptRef.current(),
        (connecting) => setReconnecting(connecting),
        (at) => setRetryAt(at),
      ),
  )
  const [tab, setTabState] = useState<Tab>('home')
  const [snapshot, setSnapshot] = useState<State | null>(null)
  const [desktopName, setDesktopName] = useState('')
  const [capabilities, setCapabilitiesState] = useState<Capability[]>([])
  const [showPair, setShowPair] = useState(false)
  const [pairing, setPairing] = useState(false)
  const [pairingError, setPairingError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const [surveyView, setSurveyView] = useState<SurveyView>('idle')
  const [guidance, setGuidance] = useState<PositionGuidance | null>(null)
  const [remote, dispatchRemote] = useReducer(remoteSurveyReducer, initialRemoteSurvey)
  // The same state, current while messages are handled, before React renders it.
  const remoteRef = useRef(initialRemoteSurvey)
  const applyRemote = useCallback((event: RemoteSurveyEvent) => {
    remoteRef.current = remoteSurveyReducer(remoteRef.current, event)
    dispatchRemote(event)
  }, [])
  /** The desktop's view when the current `capture_request` arrived. */
  const requestViewRef = useRef<RemoteView | null>(null)
  const [captureRequest, setCaptureRequest] = useState<CaptureRequest | null>(null)
  const [captureResult, setCaptureResult] = useState<CaptureResult | null>(null)
  const [captureProgress, setCaptureProgress] = useState(0)
  const [resume, setResumeState] = useState<SurveyResume | null>(null)
  // Mirrors `resume` for the message handler, which is subscribed once.
  const resumeRef = useRef<SurveyResume | null>(null)
  const setResume = useCallback((next: SurveyResume | null) => {
    resumeRef.current = next
    setResumeState(next)
  }, [])

  const captureTimer = useRef<ReturnType<typeof setInterval> | null>(null)
  const uploadedPoint = useRef<string | null>(null)
  const messageSeq = useRef(0)
  const captureCancelled = useRef(false)
  const autoStarted = useRef<CaptureRequest | null>(null)

  const nextId = useCallback((prefix: string) => `${prefix}-${(messageSeq.current += 1)}`, [])

  const clearCaptureTimer = useCallback(() => {
    if (captureTimer.current) {
      clearInterval(captureTimer.current)
      captureTimer.current = null
    }
  }, [])

  useEffect(
    () => () => {
      clearCaptureTimer()
      captureBackendRef.current?.cancel()
      captureBackendRef.current = null
    },
    [clearCaptureTimer],
  )

  const clearPairing = useCallback(
    async (reason: string | null) => {
      pairedRef.current = false
      pairingGenerationRef.current += 1
      reconnector.stop()
      setReconnecting(false)
      markOnline(false)
      captureCancelled.current = true
      clearCaptureTimer()
      captureBackendRef.current?.cancel()
      captureBackendRef.current = null
      session.disconnect()
      setSnapshot(null)
      setDesktopName('')
      setCapabilitiesState([])
      setShowPair(false)
      setPairing(false)
      setPhase('pair')
      setPairingError(reason)
      setNotice(null)
      setSurveyView('idle')
      setGuidance(null)
      setCaptureRequest(null)
      setCaptureResult(null)
      setCaptureProgress(0)
      setResume(null)
      autoStarted.current = null
      uploadedPoint.current = null
      requestViewRef.current = null
      applyRemote({ type: 'leave' })
      try {
        await Promise.all([
          SecureStore.deleteItemAsync(TOKEN_KEY),
          SecureStore.deleteItemAsync(SESSION_KEY),
          SecureStore.deleteItemAsync(DESKTOP_KEY),
          SecureStore.deleteItemAsync(HOST_KEY),
          SecureStore.deleteItemAsync(PORT_KEY),
          SecureStore.deleteItemAsync(PIN_KEY),
          SecureStore.deleteItemAsync(DEMO_KEY),
        ])
      } catch {
        // Best effort.
      }
    },
    [applyRemote, clearCaptureTimer, markOnline, reconnector, session, setResume],
  )

  const handleDisconnect = useCallback(() => {
    if (!onlineRef.current) return
    markOnline(false)
    droppedRef.current = true
    void logEvent('warn', 'connection.dropped')
    captureCancelled.current = true
    clearCaptureTimer()
    captureBackendRef.current?.cancel()
    captureBackendRef.current = null
    setCaptureProgress(0)
    setCaptureRequest(null)
    setCaptureResult(null)
    setGuidance(null)
    setResume(null)
    setSurveyView('idle')
    autoStarted.current = null
    uploadedPoint.current = null
    requestViewRef.current = null
    applyRemote({ type: 'leave' })
    // A hold-to-bypass on the phone is never left shown as active offline.
    setSnapshot((current) => (current ? { ...current, bypassed: false } : current))
    // Keep the desktop's own removal reason if it arrived just before the socket closed.
    setNotice((current) => current ?? 'Desktop disconnected')
    if (session.mode === 'network' && pairedRef.current) reconnector.start()
  }, [applyRemote, clearCaptureTimer, markOnline, reconnector, session, setResume])

  useEffect(() => {
    return session.onMessage((event: ServerEvent) => {
      switch (event.type) {
        case 'auth_ok':
          setDesktopName(event.payload.desktop.name)
          setCapabilitiesState(event.payload.capabilities)
          setResume(event.payload.resume ?? null)
          markOnline(true)
          setNotice(null)
          setPhase('ready')
          return
        case 'state':
          setSnapshot(event.payload)
          return
        case 'position_guidance':
          setGuidance(event.payload)
          setCaptureResult(null)
          setCaptureProgress(0)
          setSurveyView((current) => (current === 'capturing' ? current : 'position'))
          return
        case 'capture_request':
          // A position the desktop already stored is never recorded again.
          if (!shouldRecordPoint(resumeRef.current, event.payload.pointId)) return
          requestViewRef.current = remoteRef.current.view
          setCaptureRequest(event.payload)
          uploadedPoint.current = null
          return
        case 'capture_result':
          setCaptureResult(event.payload)
          setCaptureRequest(null)
          setSurveyView('result')
          setCaptureProgress(0)
          return
        case 'survey_ended':
          setSurveyView('ended')
          setCaptureRequest(null)
          setGuidance(null)
          setResume(null)
          applyRemote({ type: 'leave' })
          return
        case 'remote_view':
          applyRemote({ type: 'view', view: event.payload })
          return
        case 'position_update':
          applyRemote({ type: 'position', position: event.payload })
          return
        case 'error':
          // An explicit refusal without a replyTo is the desktop forgetting
          // this phone: only that, never a dropped socket, clears the pairing.
          if (!event.payload.replyTo && isPairingRefusedCode(event.payload.code)) {
            void clearPairing(FORGOTTEN_REASON)
            return
          }
          // A stale `remote_action` just waits for the next `remote_view`.
          if (event.payload.code === 'stale_view') return
          setNotice(event.payload.message)
          if (event.payload.code === 'survey_not_active') {
            setSurveyView('idle')
          }
          return
        case 'ack':
        case 'hello_ack':
          return
        default:
          return
      }
    })
  }, [applyRemote, clearPairing, markOnline, session, setResume])

  useEffect(() => session.onClose(() => handleDisconnect()), [handleDisconnect, session])

  useEffect(() => onAppForeground(() => reconnector.foreground()), [reconnector])

  useEffect(() => () => reconnector.stop(), [reconnector])

  const rememberPairing = useCallback(
    async (
      info: { desktopName: string; pairingToken?: string; sessionToken?: string },
      options: PairOptions,
    ) => {
      try {
        if (info.pairingToken) await SecureStore.setItemAsync(TOKEN_KEY, info.pairingToken)
        if (info.sessionToken) await SecureStore.setItemAsync(SESSION_KEY, info.sessionToken)
        for (const value of [info.pairingToken, info.sessionToken]) registerSecret(value)
        await SecureStore.setItemAsync(DESKTOP_KEY, info.desktopName)
        if (options.demo) {
          await SecureStore.setItemAsync(DEMO_KEY, '1')
          await Promise.all([
            SecureStore.deleteItemAsync(HOST_KEY),
            SecureStore.deleteItemAsync(PORT_KEY),
            SecureStore.deleteItemAsync(PIN_KEY),
          ])
        } else {
          await SecureStore.deleteItemAsync(DEMO_KEY)
          if (options.host) await SecureStore.setItemAsync(HOST_KEY, options.host)
          if (options.port) await SecureStore.setItemAsync(PORT_KEY, String(options.port))
          if (options.fingerprint) {
            await SecureStore.setItemAsync(PIN_KEY, options.fingerprint.toLowerCase())
          }
        }
      } catch {
        // The demo still works if the platform secure store is unavailable.
      }
    },
    [],
  )

  const reconnectAttempt = useCallback(async (): Promise<ReconnectResult> => {
    if (!pairedRef.current) return 'stopped'
    const generation = pairingGenerationRef.current
    let storedToken: string | null
    let storedSession: string | null
    let storedHost: string | null
    let storedPort: string | null
    let storedPin: string | null
    let storedDemo: string | null
    try {
      ;[storedToken, storedSession, storedHost, storedPort, storedPin, storedDemo] =
        await Promise.all([
          SecureStore.getItemAsync(TOKEN_KEY),
          SecureStore.getItemAsync(SESSION_KEY),
          SecureStore.getItemAsync(HOST_KEY),
          SecureStore.getItemAsync(PORT_KEY),
          SecureStore.getItemAsync(PIN_KEY),
          SecureStore.getItemAsync(DEMO_KEY),
        ])
    } catch {
      storedToken = null
      storedSession = null
      storedHost = null
      storedPort = null
      storedPin = null
      storedDemo = null
    }
    if (generation !== pairingGenerationRef.current || !pairedRef.current) return 'stopped'
    for (const value of [storedToken, storedSession]) registerSecret(value)
    // The demo desktop has no address and no certificate.
    const demo = session.mode === 'mock' || storedDemo === '1' || (!storedHost && !storedPin)
    if (!storedToken || (!demo && (!storedHost || !storedPin))) {
      await clearPairing(null)
      return 'missing'
    }
    const port = storedPort ? Number(storedPort) : undefined
    const options: PairOptions = demo
      ? {
          demo: true,
          token: storedToken,
          sessionToken: storedSession ?? undefined,
        }
      : {
          token: storedToken,
          sessionToken: storedSession ?? undefined,
          host: storedHost ?? undefined,
          port: Number.isFinite(port) && (port ?? 0) > 0 ? port : undefined,
          fingerprint: storedPin ?? undefined,
        }
    try {
      const info = await session.connect(options)
      if (generation !== pairingGenerationRef.current || !pairedRef.current) {
        session.disconnect()
        return 'stopped'
      }
      await rememberPairing(info, options)
      setDesktopName(info.desktopName)
      setPhase('ready')
      markOnline(true)
      setNotice(null)
      void logEvent('info', droppedRef.current ? 'connection.reconnected' : 'connection.opened')
      droppedRef.current = false
      return 'ok'
    } catch (error) {
      if (generation !== pairingGenerationRef.current || !pairedRef.current) return 'stopped'
      if (isPairingRefused(error)) {
        void logEvent('warn', 'connection.refused')
        await clearPairing(FORGOTTEN_REASON)
        return 'refused'
      }
      void logError('connection.failed', error)
      setPhase('ready')
      markOnline(false)
      return 'failed'
    }
  }, [clearPairing, markOnline, rememberPairing, session])
  useEffect(() => {
    reconnectAttemptRef.current = reconnectAttempt
  }, [reconnectAttempt])

  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const [storedToken, storedName] = await Promise.all([
          SecureStore.getItemAsync(TOKEN_KEY),
          SecureStore.getItemAsync(DESKTOP_KEY),
        ])
        if (cancelled) return
        if (!storedToken) {
          pairedRef.current = false
          setPhase('pair')
          return
        }
        pairedRef.current = true
        setDesktopName(storedName ?? '')
        setPhase('connecting')
        reconnector.start()
        await reconnector.reconnectNow()
      } catch {
        if (!cancelled) setPhase('pair')
      }
    })()
    return () => {
      cancelled = true
    }
  }, [reconnector])

  useEffect(() => {
    void startEventLog()
  }, [])

  const pair = useCallback(
    async (options: PairOptions): Promise<PairResult> => {
      setPairingError(null)
      const code = options.code?.trim() ?? ''
      if (!options.demo && !options.token && code.length > 0 && !/^[0-9]{6}$/.test(code)) {
        setPairingError('Enter the six-digit code shown on your desktop.')
        return 'failed'
      }
      if (!options.demo && !options.token && code.length === 0) {
        setPairingError('Enter the six-digit code, or scan the QR code.')
        return 'failed'
      }
      if (!options.demo && !(options.host ?? '').trim()) {
        setPairingError(
          'Scan the QR code on your desktop, or open Desktop not found? to enter its address.',
        )
        return 'failed'
      }
      if (!options.demo) {
        try {
          assertLocalHost(options.host ?? '')
        } catch (error) {
          setPairingError(error instanceof Error ? error.message : 'Enter a local desktop address.')
          return 'failed'
        }
      }
      if (session.mode === 'network' && !options.demo && !options.fingerprint && !options.token) {
        setPairingError(
          'Enter the long code under Settings > Remote devices > Details on the desktop.',
        )
        return 'failed'
      }
      setPhase('connecting')
      setPairing(true)
      void logEvent('info', 'pair.started', options.token ? 'method=token' : 'method=code')
      reconnector.stop()
      pairingGenerationRef.current += 1
      const generation = pairingGenerationRef.current
      session.disconnect()
      markOnline(false)
      try {
        const info = await session.connect({ ...options, code, deviceName: phoneName() })
        if (generation !== pairingGenerationRef.current) {
          session.disconnect()
          return 'failed'
        }
        pairedRef.current = true
        await rememberPairing(info, options)
        setDesktopName(info.desktopName)
        markOnline(true)
        setNotice(null)
        setPhase('ready')
        setShowPair(false)
        setTabState('home')
        void logEvent('info', 'pair.succeeded')
        return 'paired'
      } catch (error) {
        if (generation !== pairingGenerationRef.current) return 'failed'
        pairedRef.current = false
        markOnline(false)
        setPhase('pair')
        void logError('pair.failed', error)
        setPairingError(plainErrorText(error))
        return isPairingRefused(error) ? 'refused' : 'failed'
      } finally {
        if (generation === pairingGenerationRef.current) setPairing(false)
      }
    },
    [markOnline, rememberPairing, reconnector, session],
  )

  const forget = useCallback(async () => {
    reconnector.stop()
    pairedRef.current = false
    pairingGenerationRef.current += 1
    markOnline(false)
    await session.forget().catch(() => undefined)
    await clearPairing(null)
  }, [clearPairing, markOnline, reconnector, session])

  const reconnect = useCallback(async () => {
    if (!pairedRef.current) {
      setPairingError(null)
      setShowPair(true)
      return
    }
    if (onlineRef.current) handleDisconnect()
    else if (!reconnector.running) reconnector.start()
    setNotice(null)
    const result = await reconnector.reconnectNow()
    if (result === 'failed') {
      setNotice(
        Platform.OS === 'ios'
          ? 'Could not reach your desktop. Check it is on the same local network. On iPhone, turn on Settings › Neutrafi Remote › Local Network.'
          : 'Could not reach your desktop. Check it is on the same local network.',
      )
    }
  }, [handleDisconnect, reconnector])

  const sendPhoneLog = useCallback(async () => {
    const text = await eventLogTailForSend()
    if (!text) throw new Error('The phone log is empty.')
    try {
      await session.sendPhoneLog(text)
    } catch (error) {
      void logError('phone_log.send.failed', error)
      throw error
    }
  }, [session])

  const setTab = useCallback((next: Tab) => {
    setTabState(next)
    setNotice(null)
  }, [])

  const openPair = useCallback(() => {
    setPairingError(null)
    setShowPair(true)
  }, [])

  const closePair = useCallback(() => setShowPair(false), [])

  const setVolume = useCallback(
    (volume: number) => {
      session.send(makeMessage(nextId('m'), 'set_volume', { volume }))
    },
    [nextId, session],
  )

  const setMute = useCallback(
    (mute: boolean) => {
      session.send(makeMessage(nextId('m'), 'set_mute', { mute }))
    },
    [nextId, session],
  )

  const setCorrection = useCallback(
    (enabled: boolean) => {
      session.send(makeMessage(nextId('m'), 'set_correction', { enabled }))
    },
    [nextId, session],
  )

  const bypassHold = useCallback(() => {
    session.send(makeMessage(nextId('m'), 'bypass_hold', {}))
  }, [nextId, session])

  const bypassRelease = useCallback(() => {
    session.send(makeMessage(nextId('m'), 'bypass_release', {}))
  }, [nextId, session])

  const switchProfile = useCallback(
    (profileId: string) => {
      session.send(makeMessage(nextId('m'), 'switch_profile', { profileId }))
    },
    [nextId, session],
  )

  const switchOutput = useCallback(
    (deviceId: string) => {
      session.send(makeMessage(nextId('m'), 'switch_output', { deviceId }))
    },
    [nextId, session],
  )

  const sendRemoteAction = useCallback(
    (action: RemoteAction) => {
      session.send(makeMessage(nextId('m'), 'remote_action', action))
    },
    [nextId, session],
  )

  const {
    joinSurvey,
    beginCapture,
    cancelCapture,
    dismissSurvey,
    nextPoint,
    redoPoint,
    leaveSurvey,
    micBlocked,
  } = useSurveyCapture({
    phase,
    onlineRef,
    session,
    nextId,
    setSurveyView,
    captureCancelledRef: captureCancelled,
    setNotice,
    captureBackendRef,
    setCaptureProgress,
    clearCaptureTimer,
    captureTimerRef: captureTimer,
    captureRequest,
    surveyView,
    requestViewRef,
    autoStartedRef: autoStarted,
    uploadedPointRef: uploadedPoint,
    captureProgress,
    setGuidance,
    setCaptureResult,
    setCaptureRequest,
    applyRemote,
    setTabState,
    guidance,
  })
  const profiles = snapshot?.profiles ?? []
  const activeProfile = profiles.find((profile) => profile.id === snapshot?.activeProfileId) ?? null
  const connection: ConnectionState =
    phase === 'pair' || phase === 'boot'
      ? 'offline'
      : phase === 'connecting' || reconnecting
        ? 'connecting'
        : online
          ? 'connected'
          : 'offline'

  const value: AppContextValue = {
    phase,
    tab,
    mode: session.mode,
    setTab,
    connection,
    desktopName,
    snapshot,
    capabilities,
    showPair,
    pairing,
    openPair,
    closePair,
    pairingError,
    pair,
    forget,
    reconnect,
    surveyView,
    guidance,
    remoteView: remote.view,
    remotePosition: remote.position,
    sendRemoteAction,
    resume,
    resumeText: resumeNotice(resume),
    captureRequest,
    captureResult,
    captureProgress,
    joinSurvey,
    beginCapture,
    cancelCapture,
    dismissSurvey,
    nextPoint,
    redoPoint,
    leaveSurvey,
    micBlocked,
    setVolume,
    setMute,
    setCorrection,
    bypassHold,
    bypassRelease,
    switchProfile,
    switchOutput,
    sendPhoneLog,
    profiles,
    activeProfile,
    notice,
    clearNotice: () => setNotice(null),
    retryAt,
  }

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>
}

export function useApp(): AppContextValue {
  const value = useContext(AppContext)
  if (!value) throw new Error('useApp must be used inside AppStateProvider')
  return value
}

export type { Phase, SurveyView, Tab } from './appStateTypes'
