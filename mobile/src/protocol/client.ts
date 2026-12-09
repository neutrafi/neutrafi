/**
 * Typed NFRP v1 client over WebSocket, plus the transport seam used by tests
 * and by a future native pinned-TLS module.
 *
 * NOTE ON CERTIFICATE PINNING
 * React Native's built-in WebSocket does not expose the peer certificate, so
 * this browser-style transport cannot verify the QR fingerprint by itself.
 * The app ships with `MockServer` only. A production pairing must provide a
 * native transport that performs the SHA-256 pin check before handing the
 * socket to `ProtocolClient`; `pinnedFingerprint` below is a required reminder,
 * not a substitute. See docs/protocol/LOCAL_PROTOCOL.md §12.2.
 */
import { encodeMessage, isServerEvent, makeMessage, parseMessage } from './messages';
import type {
  Ack,
  AckMessage,
  Auth,
  AuthOk,
  ClientMessage,
  ErrorMessage,
  ErrorPayload,
  Hello,
  HelloAck,
  Message,
  MessageType,
  ServerEvent,
} from './types';
import { PROTOCOL_VERSION } from './types';

export interface ClientTransport {
  open(): Promise<void>;
  send(text: string): void;
  close(): void;
  onMessage(handler: (text: string) => void): () => void;
  onClose(handler: (reason: string) => void): () => void;
  /** Whether `startMicStream` can stream the mic on this socket (v1.3). */
  canStreamMic?(): boolean;
  /** Stream the mic as OVS1 binary frames on this socket (v1.3). */
  startMicStream?(streamNo: number, frameSamples: number, maxSeconds: number): Promise<void>;
  stopMicStream?(): void;
  /** The stream ended by itself: `final` after maxSeconds, or `failed`. */
  onMicStreamEnd?(handler: (streamNo: number, reason: string) => void): () => void;
}

/** Browser/React Native WebSocket transport. See the pinning note above. */
export class WebSocketTransport implements ClientTransport {
  private socket: WebSocket | null = null;
  private readonly messageHandlers = new Set<(text: string) => void>();
  private readonly closeHandlers = new Set<(reason: string) => void>();

  constructor(
    readonly url: string,
    readonly pinnedFingerprint: string,
  ) {
    if (!/^sha256:[0-9a-f]{64}$/.test(pinnedFingerprint)) {
      throw new Error('A pinned certificate fingerprint is required.');
    }
  }

  open(): Promise<void> {
    return new Promise((resolve, reject) => {
      const socket = new WebSocket(this.url);
      this.socket = socket;
      socket.onopen = () => resolve();
      socket.onerror = () => reject(new Error('Could not open the local WebSocket.'));
      socket.onclose = (event) => {
        for (const handler of this.closeHandlers) handler(event.reason || 'closed');
      };
      socket.onmessage = (event) => {
        if (typeof event.data === 'string') {
          for (const handler of this.messageHandlers) handler(event.data);
        }
      };
    });
  }

  send(text: string): void {
    if (!this.socket || this.socket.readyState !== 1) throw new Error('The local socket is not open.');
    this.socket.send(text);
  }

  close(): void {
    this.socket?.close();
    this.socket = null;
  }

  onMessage(handler: (text: string) => void): () => void {
    this.messageHandlers.add(handler);
    return () => this.messageHandlers.delete(handler);
  }

  onClose(handler: (reason: string) => void): () => void {
    this.closeHandlers.add(handler);
    return () => this.closeHandlers.delete(handler);
  }
}

interface Waiter<T> {
  type: MessageType;
  resolve: (value: T) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

export class ProtocolClient {
  private nextId = 0;
  private readonly eventHandlers = new Set<(event: ServerEvent) => void>();
  private readonly pendingByType = new Map<MessageType, Waiter<unknown>>();
  private readonly pendingById = new Map<string, Waiter<unknown>>();
  private readonly unsubscribers: Array<() => void> = [];

  constructor(
    private readonly transport: ClientTransport,
    private readonly timeoutMs = 10_000,
  ) {
    this.unsubscribers.push(transport.onMessage((text) => this.receive(text)));
    this.unsubscribers.push(
      transport.onClose((reason) => {
        this.failAll(new Error(`Disconnected: ${reason || 'local socket closed'}`));
      }),
    );
  }

  onEvent(handler: (event: ServerEvent) => void): () => void {
    this.eventHandlers.add(handler);
    return () => this.eventHandlers.delete(handler);
  }

  /** `hello` → `hello_ack` → `auth` → `auth_ok`, with protocol version check. */
  async connect(hello: Hello, auth: Auth): Promise<AuthOk> {
    await this.transport.open();
    const welcome = await this.request<HelloAck>('hello', hello);
    if (welcome.protocolVersion !== PROTOCOL_VERSION) {
      throw new Error(`Desktop speaks protocol ${welcome.protocolVersion}; this app needs ${PROTOCOL_VERSION}.`);
    }
    return this.request<AuthOk>('auth', auth);
  }

  async sendCommand<K extends ClientMessage['type']>(
    type: K,
    payload: Extract<ClientMessage, { type: K }>['payload'],
  ): Promise<Ack> {
    return this.request<Ack>(type, payload);
  }

  /** Send a pre-built client message without registering a reply waiter. */
  sendRaw(message: ClientMessage): void {
    this.transport.send(encodeMessage(message as unknown as Message));
  }

  /** Answer a desktop request, such as `mic_stream_request`, with `ack` or `error`. */
  reply(message: AckMessage | ErrorMessage): void {
    this.transport.send(encodeMessage(message as unknown as Message));
  }

  close(): void {
    for (const unsubscribe of this.unsubscribers) unsubscribe();
    this.transport.close();
    this.failAll(new Error('Client closed.'));
  }

  private request<T>(type: MessageType, payload: unknown): Promise<T> {
    const id = `c-${(this.nextId += 1)}`;
    return new Promise<T>((resolve, reject) => {
      const responseType = type === 'hello' ? 'hello_ack' : type === 'auth' ? 'auth_ok' : type;
      const timer = setTimeout(() => {
        this.pendingByType.delete(responseType);
        this.pendingById.delete(id);
        reject(new Error(`Timed out waiting for ${type}.`));
      }, this.timeoutMs);
      const waiter: Waiter<unknown> = { type, resolve: resolve as (value: unknown) => void, reject, timer };
      if (type === 'hello' || type === 'auth') {
        this.pendingByType.set(responseType, waiter);
      } else {
        this.pendingById.set(id, waiter);
      }
      this.transport.send(encodeMessage(makeMessage(id, type as ClientMessage['type'], payload as never)));
    });
  }

  private receive(text: string): void {
    let message;
    try {
      message = parseMessage(text);
    } catch {
      return;
    }
    if (message.type === 'hello_ack' || message.type === 'auth_ok') {
      const waiter = this.pendingByType.get(message.type);
      if (waiter) {
        clearTimeout(waiter.timer);
        this.pendingByType.delete(message.type);
        waiter.resolve(message.payload);
      }
      return;
    }
    if (message.type === 'ack' || message.type === 'error') {
      const replyTo = message.payload.replyTo;
      if (replyTo) {
        const waiter = this.pendingById.get(replyTo);
        if (waiter) {
          clearTimeout(waiter.timer);
          this.pendingById.delete(replyTo);
          if (message.type === 'error') waiter.reject(new Error(formatError(message.payload)));
          else waiter.resolve(message.payload);
        }
      }
      if (message.type === 'error') {
        for (const handler of this.eventHandlers) handler(message);
      }
      return;
    }
    if (isServerEvent(message)) {
      for (const handler of this.eventHandlers) handler(message);
    }
  }

  private failAll(error: Error): void {
    for (const waiter of [...this.pendingByType.values(), ...this.pendingById.values()]) {
      clearTimeout(waiter.timer);
      waiter.reject(error);
    }
    this.pendingByType.clear();
    this.pendingById.clear();
  }
}

function formatError(error: ErrorPayload): string {
  return `${error.code}: ${error.message}`;
}
