import React, { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import * as SecureStore from 'expo-secure-store';

import { makeMessage } from '../protocol/messages';
import { MockServer, MOCK_DESKTOP_NAME, MOCK_PAIRING_TOKEN } from '../protocol/mockServer';
import { demoPcm, pcmChunk } from '../protocol/pcm';
import type {
  CaptureRequest,
  CaptureResult,
  PositionGuidance,
  ProfileSummary,
  ServerEvent,
  State,
} from '../protocol/types';

const TOKEN_KEY = 'neutrafi.remote.pairingToken';
const DESKTOP_KEY = 'neutrafi.remote.desktopName';
const MOCK_SURVEY_ID = 'srv_room01';

export type Phase = 'boot' | 'pair' | 'connecting' | 'ready';
export type Tab = 'home' | 'calibrate' | 'settings';
export type SurveyView = 'idle' | 'position' | 'capturing' | 'result' | 'ended';
export type ConnectionState = 'connecting' | 'connected' | 'offline';

interface AppContextValue {
  phase: Phase;
  tab: Tab;
  setTab: (tab: Tab) => void;
  connection: ConnectionState;
  desktopName: string;
  snapshot: State | null;
  showPair: boolean;
  openPair: () => void;
  closePair: () => void;
  pairingError: string | null;
  pair: (options: { code?: string; host?: string; token?: string; demo?: boolean }) => Promise<void>;
  forget: () => Promise<void>;

  surveyView: SurveyView;
  guidance: PositionGuidance | null;
  captureRequest: CaptureRequest | null;
  captureResult: CaptureResult | null;
  captureProgress: number;
  joinSurvey: () => void;
  beginCapture: () => void;
  cancelCapture: () => void;
  dismissSurvey: () => void;
  nextPoint: () => void;
  redoPoint: () => void;
  leaveSurvey: () => void;

  setVolume: (volume: number) => void;
  setMute: (mute: boolean) => void;
  setCorrection: (enabled: boolean) => void;
  bypassHold: () => void;
  bypassRelease: () => void;
  switchProfile: (profileId: string) => void;

  profiles: ProfileSummary[];
  activeProfile: ProfileSummary | null;
  notice: string | null;
  clearNotice: () => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppStateProvider({ children }: { children: React.ReactNode }) {
  const serverRef = useRef<MockServer | null>(null);
  if (!serverRef.current) serverRef.current = new MockServer();
  const server = serverRef.current;

  const [phase, setPhase] = useState<Phase>('boot');
  const [tab, setTabState] = useState<Tab>('home');
  const [snapshot, setSnapshot] = useState<State | null>(null);
  const [desktopName, setDesktopName] = useState(MOCK_DESKTOP_NAME);
  const [showPair, setShowPair] = useState(false);
  const [pairingError, setPairingError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [surveyView, setSurveyView] = useState<SurveyView>('idle');
  const [guidance, setGuidance] = useState<PositionGuidance | null>(null);
  const [captureRequest, setCaptureRequest] = useState<CaptureRequest | null>(null);
  const [captureResult, setCaptureResult] = useState<CaptureResult | null>(null);
  const [captureProgress, setCaptureProgress] = useState(0);

  const captureTimer = useRef<ReturnType<typeof setInterval> | null>(null);
  const uploadedPoint = useRef<string | null>(null);
  const messageSeq = useRef(0);

  const nextId = useCallback((prefix: string) => `${prefix}-${(messageSeq.current += 1)}`, []);

  const clearCaptureTimer = useCallback(() => {
    if (captureTimer.current) {
      clearInterval(captureTimer.current);
      captureTimer.current = null;
    }
  }, []);

  useEffect(() => () => clearCaptureTimer(), [clearCaptureTimer]);

  useEffect(() => {
    return server.onMessage((event: ServerEvent) => {
      switch (event.type) {
        case 'auth_ok':
          setDesktopName(event.payload.desktop.name);
          setPhase('ready');
          return;
        case 'state':
          setSnapshot(event.payload);
          return;
        case 'position_guidance':
          setGuidance(event.payload);
          setCaptureResult(null);
          setCaptureProgress(0);
          setSurveyView((current) => (current === 'capturing' ? current : 'position'));
          return;
        case 'capture_request':
          setCaptureRequest(event.payload);
          uploadedPoint.current = null;
          return;
        case 'capture_result':
          setCaptureResult(event.payload);
          setCaptureRequest(null);
          setSurveyView('result');
          setCaptureProgress(0);
          return;
        case 'survey_ended':
          setSurveyView('ended');
          setCaptureRequest(null);
          setGuidance(null);
          return;
        case 'error':
          setNotice(event.payload.message);
          if (event.payload.code === 'survey_not_active') {
            setSurveyView('idle');
          }
          return;
        case 'ack':
        case 'hello_ack':
          return;
        default:
          return;
      }
    });
  }, [server]);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const storedToken = await SecureStore.getItemAsync(TOKEN_KEY);
        const storedName = await SecureStore.getItemAsync(DESKTOP_KEY);
        if (cancelled) return;
        if (storedToken) {
          setDesktopName(storedName ?? MOCK_DESKTOP_NAME);
          setPhase('connecting');
          await server.connect({ token: storedToken });
          if (!cancelled) setPhase('ready');
        } else {
          setPhase('pair');
        }
      } catch {
        if (!cancelled) setPhase('pair');
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [server]);

  const rememberPairing = useCallback(async (name: string) => {
    try {
      await SecureStore.setItemAsync(TOKEN_KEY, MOCK_PAIRING_TOKEN);
      await SecureStore.setItemAsync(DESKTOP_KEY, name);
    } catch {
      // The demo still works if the platform secure store is unavailable.
    }
  }, []);

  const pair = useCallback(
    async (options: { code?: string; host?: string; token?: string; demo?: boolean }) => {
      setPairingError(null);
      const code = options.code?.trim() ?? '';
      if (!options.demo && !options.token && code.length > 0 && !/^[0-9]{6}$/.test(code)) {
        setPairingError('Enter the six-digit code shown on your Mac.');
        return;
      }
      if (!options.demo && !options.token && code.length === 0) {
        setPairingError('Enter the six-digit code, or scan the QR code.');
        return;
      }
      setPhase('connecting');
      try {
        await server.connect({ code, host: options.host });
        await rememberPairing(MOCK_DESKTOP_NAME);
        setDesktopName(MOCK_DESKTOP_NAME);
        setPhase('ready');
        setShowPair(false);
        setTabState('home');
      } catch (error) {
        setPhase('pair');
        setPairingError(error instanceof Error ? error.message : 'Could not reach that desktop.');
      }
    },
    [rememberPairing, server],
  );

  const forget = useCallback(async () => {
    server.disconnect();
    try {
      await SecureStore.deleteItemAsync(TOKEN_KEY);
      await SecureStore.deleteItemAsync(DESKTOP_KEY);
    } catch {
      // Best effort.
    }
    setSnapshot(null);
    setDesktopName(MOCK_DESKTOP_NAME);
    setShowPair(false);
    setPhase('pair');
    setSurveyView('idle');
    setGuidance(null);
    setCaptureResult(null);
  }, [server]);

  const setTab = useCallback((next: Tab) => {
    setTabState(next);
    setNotice(null);
  }, []);

  const openPair = useCallback(() => {
    setPairingError(null);
    setShowPair(true);
  }, []);

  const closePair = useCallback(() => setShowPair(false), []);

  const setVolume = useCallback(
    (volume: number) => {
      server.send(makeMessage(nextId('c'), 'set_volume', { volume }));
    },
    [nextId, server],
  );

  const setMute = useCallback(
    (mute: boolean) => {
      server.send(makeMessage(nextId('c'), 'set_mute', { mute }));
    },
    [nextId, server],
  );

  const setCorrection = useCallback(
    (enabled: boolean) => {
      server.send(makeMessage(nextId('c'), 'set_correction', { enabled }));
    },
    [nextId, server],
  );

  const bypassHold = useCallback(() => {
    server.send(makeMessage(nextId('c'), 'bypass_hold', {}));
  }, [nextId, server]);

  const bypassRelease = useCallback(() => {
    server.send(makeMessage(nextId('c'), 'bypass_release', {}));
  }, [nextId, server]);

  const switchProfile = useCallback(
    (profileId: string) => {
      server.send(makeMessage(nextId('c'), 'switch_profile', { profileId }));
    },
    [nextId, server],
  );

  const joinSurvey = useCallback(() => {
    if (phase !== 'ready') return;
    server.send(makeMessage(nextId('c'), 'survey_join', { surveyId: MOCK_SURVEY_ID, role: 'phone_mic' }));
    setSurveyView('position');
  }, [nextId, phase, server]);

  const beginCapture = useCallback(() => {
    if (!captureRequest || surveyView !== 'position') return;
    setCaptureProgress(0);
    setSurveyView('capturing');
    clearCaptureTimer();
    captureTimer.current = setInterval(() => {
      setCaptureProgress((value) => Math.min(100, value + 5));
    }, 400);
  }, [captureRequest, clearCaptureTimer, surveyView]);

  const uploadMockCapture = useCallback(() => {
    if (!captureRequest) return;
    if (uploadedPoint.current === captureRequest.pointId) return;
    uploadedPoint.current = captureRequest.pointId;
    const chunks = 8;
    for (let sequence = 0; sequence < chunks; sequence += 1) {
      const chunk = pcmChunk(demoPcm(48000, 100));
      server.send(
        makeMessage(nextId('c'), 'capture_upload', {
          surveyId: captureRequest.surveyId,
          pointId: captureRequest.pointId,
          sequence,
          sampleCount: chunk.sampleCount,
          pcmBase64: chunk.base64,
          sha256: chunk.sha256,
          final: sequence === chunks - 1,
          capturedAtMs: Date.now(),
        }),
      );
    }
  }, [captureRequest, nextId, server]);

  useEffect(() => {
    if (surveyView === 'capturing' && captureProgress >= 100) {
      clearCaptureTimer();
      uploadMockCapture();
    }
  }, [captureProgress, surveyView, clearCaptureTimer, uploadMockCapture]);

  const cancelCapture = useCallback(() => {
    clearCaptureTimer();
    setCaptureProgress(0);
    setSurveyView('position');
    server.requestCapture();
  }, [clearCaptureTimer, server]);

  const dismissSurvey = useCallback(() => {
    clearCaptureTimer();
    setSurveyView('idle');
    setGuidance(null);
    setCaptureResult(null);
    setCaptureRequest(null);
    setTabState('home');
  }, [clearCaptureTimer]);

  const nextPoint = useCallback(() => {
    setCaptureResult(null);
    setCaptureProgress(0);
    server.nextPoint();
  }, [server]);

  const redoPoint = useCallback(() => {
    setCaptureResult(null);
    setCaptureProgress(0);
    server.redoPoint();
  }, [server]);

  const leaveSurvey = useCallback(() => {
    clearCaptureTimer();
    server.endSurvey('desktop_ended');
    setSurveyView('idle');
    setGuidance(null);
    setCaptureResult(null);
    setTabState('home');
  }, [clearCaptureTimer, server]);

  const profiles = snapshot?.profiles ?? [];
  const activeProfile = profiles.find((profile) => profile.id === snapshot?.activeProfileId) ?? null;
  const connection: ConnectionState = phase === 'ready' && snapshot ? 'connected' : phase === 'connecting' ? 'connecting' : 'offline';

  const value: AppContextValue = {
    phase,
    tab,
    setTab,
    connection,
    desktopName,
    snapshot,
    showPair,
    openPair,
    closePair,
    pairingError,
    pair,
    forget,
    surveyView,
    guidance,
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
    setVolume,
    setMute,
    setCorrection,
    bypassHold,
    bypassRelease,
    switchProfile,
    profiles,
    activeProfile,
    notice,
    clearNotice: () => setNotice(null),
  };

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

export function useApp(): AppContextValue {
  const value = useContext(AppContext);
  if (!value) throw new Error('useApp must be used inside AppStateProvider');
  return value;
}
