/**
 * Throttle for device-volume drags.
 *
 * A native range input fires `change` for every pixel. Sending one CoreAudio
 * write per event floods the HAL and races with the `device://changed`
 * listener. This helper writes at most once per interval and always commits
 * the value the user released on.
 *
 * It is deliberately framework-free so it can be unit-tested with fake timers
 * and reused by any volume control (device rows, popover, master knob).
 */

export interface VolumeThrottleOptions {
  /** Minimum time between writes. The desktop backend coalesces at 30 ms. */
  intervalMs?: number
  /** Performs the actual write. May be async. */
  commit: (value: number) => void | Promise<void>
  /** Injectable clock for tests. */
  now?: () => number
}

export class VolumeThrottle {
  private readonly intervalMs: number
  private readonly commit: (value: number) => void | Promise<void>
  private readonly now: () => number
  private latest: number | null = null
  private lastSent: number | null = null
  private lastWriteAt = Number.NEGATIVE_INFINITY
  private timer: ReturnType<typeof setTimeout> | null = null
  private chain: Promise<void> = Promise.resolve()

  constructor(options: VolumeThrottleOptions) {
    this.intervalMs = options.intervalMs ?? 30
    this.commit = options.commit
    this.now = options.now ?? (() => Date.now())
  }

  /** New value from a drag event. Never awaits. */
  push(value: number): void {
    this.latest = value
    if (this.timer !== null) return
    const elapsed = this.now() - this.lastWriteAt
    if (elapsed >= this.intervalMs) {
      this.sendLatest()
      return
    }
    this.timer = setTimeout(() => {
      this.timer = null
      this.sendLatest()
    }, this.intervalMs - elapsed)
  }

  /**
   * Final value on release. Cancels a pending tick and writes the latest value
   * immediately, even if it arrived inside the throttle window.
   */
  async flush(value?: number): Promise<void> {
    if (value !== undefined) this.latest = value
    this.clearTimer()
    this.sendLatest()
    await this.chain
  }

  /** Drop a pending tick without writing (used when a row unmounts). */
  cancel(): void {
    this.clearTimer()
    this.latest = null
  }

  /** The newest value accepted but not yet sent, for tests and diagnostics. */
  get pending(): number | null {
    return this.latest === this.lastSent ? null : this.latest
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer)
      this.timer = null
    }
  }

  private sendLatest(): void {
    if (this.latest === null || this.latest === this.lastSent) return
    const value = this.latest
    this.lastSent = value
    this.lastWriteAt = this.now()
    // Serialise writes so a slow device cannot reorder levels.
    this.chain = this.chain.then(() => this.commit(value))
  }
}
