/**
 * Thin JS edge over the local Expo module `neutrafi-pinned-ws`.
 *
 * The module exists because React Native's WebSocket cannot inspect the peer
 * certificate (protocol §12.2). It performs the leaf SHA-256 pin check before
 * the socket is handed to `ProtocolClient`, and it captures float32 PCM for
 * survey uploads.
 *
 * Expo Go does not contain this module, so that build can only show the demo
 * desktop. A development or release build uses the real transport by default;
 * `EXPO_PUBLIC_NEUTRAFI_TRANSPORT=mock` forces the demo-only mode for tests.
 */
import { EventEmitter, requireNativeModule } from 'expo'

// Expo native modules are emitter instances at runtime; `requireNativeModule`
// returns `any`, which keeps both method calls and `EventEmitter` construction
// correctly typed without inventing a second interface.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
let nativeModule: any = null
try {
  nativeModule = requireNativeModule('NeutrafiPinnedWs')
} catch {
  nativeModule = null
}

export function isNativeTransportAvailable(): boolean {
  return nativeModule !== null
}

export interface PinnedMessageEvent {
  id: string
  data: string
}

export interface PinnedCloseEvent {
  id: string
  reason?: string
}

export function addPinnedListener<T>(event: string, handler: (payload: T) => void): () => void {
  if (!nativeModule) return () => undefined
  const emitter = new EventEmitter<Record<string, (payload: T) => void>>(nativeModule)
  const subscription = emitter.addListener(event, handler)
  return () => subscription.remove()
}

export function connectPinnedSocket(id: string, url: string, fingerprint: string): Promise<void> {
  if (!nativeModule) {
    return Promise.reject(
      new Error('The pinned transport is not in this build. Use an Expo development build.'),
    )
  }
  return nativeModule.connect(id, url, fingerprint)
}

export function sendPinnedSocket(id: string, text: string): void {
  nativeModule?.send(id, text)
}

export function closePinnedSocket(id: string): void {
  nativeModule?.close(id)
}

/** 32 random bytes from the cryptographic source of the platform, as 64 lowercase hex characters. */
export function randomNonce(): string {
  const nonce: unknown = nativeModule?.randomNonce?.()
  // No weaker source instead: the check number is worth nothing when this can be guessed.
  if (typeof nonce !== 'string' || !/^[0-9a-f]{64}$/.test(nonce)) {
    throw new Error('This build cannot pair with a code. Update the app, or scan the QR code.')
  }
  return nonce
}

/** Record 48 kHz mono float32; the module returns base64 of little-endian f32. */
export function recordPcmBase64(id: string, durationMs: number): Promise<string> {
  if (!nativeModule) {
    return Promise.reject(
      new Error('Microphone capture is not in this build. Use an Expo development build.'),
    )
  }
  return nativeModule.record(id, durationMs)
}

export function stopPcmRecording(id: string): void {
  nativeModule?.stopRecording(id)
}

export interface PinnedMicStreamEndEvent {
  id: string
  streamNo: number
  /** `final` after maxSeconds, or `failed`. */
  reason: string
}

/** Whether this build can stream the mic as OVS1 binary frames (protocol v1.3). */
export function isMicStreamAvailable(): boolean {
  return typeof nativeModule?.startMicStream === 'function'
}

/** Stream 48 kHz mono float32 as OVS1 binary frames on socket `id`. */
export function startPinnedMicStream(
  id: string,
  streamNo: number,
  frameSamples: number,
  maxSeconds: number,
): Promise<void> {
  if (!isMicStreamAvailable()) {
    return Promise.reject(new Error('Mic streaming is not in this build. Update the app.'))
  }
  return nativeModule.startMicStream(id, streamNo, frameSamples, maxSeconds)
}

export function stopPinnedMicStream(id: string): void {
  if (isMicStreamAvailable()) nativeModule.stopMicStream(id)
}

/** One `_neutrafi._tcp` service from `browseDesktops` (protocol §3). */
export interface FoundService {
  name: string
  host: string
  port: number
  txt: Record<string, string>
}

/**
 * Browse for desktops for `timeoutMs`. Rejects with code `local_network_denied`
 * on iOS when Local Network access is off.
 */
export function browseDesktops(timeoutMs: number): Promise<FoundService[]> {
  if (typeof nativeModule?.browse !== 'function') {
    return Promise.reject(new Error('Desktop search is not in this build. Update the app.'))
  }
  return nativeModule.browse(timeoutMs)
}

/** Keep the screen awake, or stop doing so (no-op without the native module). */
export function setKeepAwake(on: boolean): void {
  nativeModule?.keepAwake?.(on)
}
