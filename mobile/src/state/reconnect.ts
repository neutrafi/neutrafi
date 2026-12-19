/**
 * Automatic reconnect while the phone is paired and offline.
 *
 * Delays follow the protocol reconnect policy: 1, 2, 5, 10, then every 20 s.
 * Only one connection attempt runs at a time; a foreground event or manual
 * Reconnect cancels the pending wait and tries at once.
 */
const RECONNECT_DELAYS_MS = [1_000, 2_000, 5_000, 10_000, 20_000] as const

export type ReconnectResult = 'ok' | 'refused' | 'failed' | 'missing' | 'stopped'

export class Reconnector {
  private timer: ReturnType<typeof setTimeout> | null = null
  private inFlight: Promise<ReconnectResult> | null = null
  private retryIndex = 0
  private active = false

  constructor(
    private readonly attempt: () => Promise<ReconnectResult>,
    private readonly onConnecting: (connecting: boolean) => void = () => undefined,
    /** Epoch ms of the next automatic try, or null while none is pending. */
    private readonly onNextTry: (at: number | null) => void = () => undefined,
  ) {}

  get running(): boolean {
    return this.active
  }

  /** Start retrying after a drop or a failed initial connect. */
  start(): void {
    this.clearTimer()
    this.active = true
    this.retryIndex = 0
    this.schedule()
  }

  /** Stop retries: the user forgot, the demo is active, or the token was refused. */
  stop(): void {
    this.active = false
    this.retryIndex = 0
    this.clearTimer()
  }

  /** User pressed Reconnect: try now, even when retries were not active yet. */
  reconnectNow(): Promise<ReconnectResult> {
    if (this.inFlight) return this.inFlight
    return this.run()
  }

  /** App came back to the foreground: retry at once if a wait is pending. */
  foreground(): void {
    if (!this.active || this.inFlight) return
    this.clearTimer()
    void this.run()
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer)
      this.timer = null
    }
    this.onNextTry(null)
  }

  private schedule(): void {
    if (!this.active || this.timer !== null || this.inFlight !== null) return
    const delay = RECONNECT_DELAYS_MS[Math.min(this.retryIndex, RECONNECT_DELAYS_MS.length - 1)]
    this.timer = setTimeout(() => {
      this.timer = null
      if (this.active && this.inFlight === null) void this.run()
    }, delay)
    this.onNextTry(Date.now() + delay)
  }

  private run(): Promise<ReconnectResult> {
    this.clearTimer()
    this.onConnecting(true)
    const operation = (async (): Promise<ReconnectResult> => {
      let result: ReconnectResult
      try {
        result = await this.attempt()
      } catch {
        result = 'failed'
      }
      if (result === 'failed') {
        this.retryIndex += 1
      } else if (result === 'ok') {
        this.stop()
      } else if (result === 'missing' || result === 'stopped' || result === 'refused') {
        this.stop()
      }
      this.inFlight = null
      this.onConnecting(false)
      if (result === 'failed' && this.active) this.schedule()
      return result
    })()
    this.inFlight = operation
    return operation
  }
}
