import { spawn, type ChildProcess } from 'node:child_process'
import { once } from 'node:events'
import type { CDPSession, Page } from '@playwright/test'

export const FPS = 60
const FRAME_MS = 1000 / FPS

/** Draws one step of a movement. `eased` goes from 0 to 1, slowly at both ends. */
type Draw = (eased: number) => Promise<unknown>

/**
 * Films the page one picture at a time. The app's clock and its animations stand still between two
 * pictures, so the clip is equally smooth on a slow computer.
 *
 * While it films, `page.waitForTimeout` waits in clip time and `page.mouse.move` glides.
 */
export class Film {
  frame = 0
  private mouse = { x: 0, y: 0 }
  private stopped = false
  private failure: unknown = null
  private motion: { draw: Draw; frames: number; done: number } | null = null
  private waiting: Array<{ until: number; wake: () => void }> = []
  private running: Promise<void> = Promise.resolve()
  private real: { wait: Page['waitForTimeout']; move: Page['mouse']['move'] }

  private constructor(
    private page: Page,
    private cdp: CDPSession,
    private encoder: ChildProcess,
  ) {
    this.real = {
      wait: page.waitForTimeout.bind(page),
      move: page.mouse.move.bind(page.mouse),
    }
  }

  static async start(
    page: Page,
    ffmpeg: string,
    output: string[],
    mouse: { x: number; y: number },
  ): Promise<Film> {
    const input = ['-f', 'image2pipe', '-c:v', 'mjpeg', '-framerate', String(FPS), '-i', '-']
    const encoder = spawn(ffmpeg, ['-y', '-loglevel', 'error', ...input, ...output], {
      stdio: ['pipe', 'inherit', 'inherit'],
    })
    const film = new Film(page, await page.context().newCDPSession(page), encoder)
    film.mouse = mouse
    // An animation that starts between two pictures must not move on by itself.
    await film.cdp.send('Animation.enable')
    await film.cdp.send('Animation.setPlaybackRate', { playbackRate: 0 })
    await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 100)
    await film.real.move(film.mouse.x, film.mouse.y)
    page.waitForTimeout = (ms) => film.wait(ms)
    page.mouse.move = (x, y) => film.glide(x, y)
    film.running = film.run().catch((error: unknown) => {
      film.failure = error
      film.waiting.splice(0).forEach(({ wake }) => wake())
    })
    return film
  }

  async stop(): Promise<void> {
    this.stopped = true
    await this.running
    this.page.waitForTimeout = this.real.wait
    this.page.mouse.move = this.real.move
    await this.cdp.send('Animation.setPlaybackRate', { playbackRate: 1 })
    await this.page.clock.resume()
    const closed = once(this.encoder, 'close')
    this.encoder.stdin?.end()
    const [code] = (await closed) as [number]
    if (this.failure) throw this.failure
    if (code !== 0) throw new Error(`ffmpeg ended with ${code}`)
  }

  private async wait(ms: number): Promise<void> {
    const until = this.frame + Math.round(ms / FRAME_MS)
    if (!this.failure) await new Promise<void>((wake) => this.waiting.push({ until, wake }))
    if (this.failure) throw this.failure
  }

  /** Runs `draw` once for each picture of the next `ms`. */
  async move(ms: number, draw: Draw): Promise<void> {
    this.motion = { draw, frames: Math.max(1, Math.round(ms / FRAME_MS)), done: 0 }
    await this.wait(ms)
  }

  /** The pointer speeds up, slows down and takes a slight curve, as a hand does. */
  private async glide(x: number, y: number): Promise<void> {
    const from = { ...this.mouse }
    const [dx, dy] = [x - from.x, y - from.y]
    const distance = Math.hypot(dx, dy)
    this.mouse = { x, y }
    await this.move(distance < 2 ? 0 : Math.min(950, 380 + distance * 0.6), (eased) => {
      const bow = Math.sin(Math.PI * eased) * 0.05
      return this.real.move(from.x + dx * eased - dy * bow, from.y + dy * eased + dx * bow)
    })
  }

  private async run(): Promise<void> {
    while (!this.stopped) {
      const now = Math.round(this.frame * FRAME_MS)
      await this.page.clock.runFor(Math.round((this.frame + 1) * FRAME_MS) - now)
      if (this.motion) {
        const { draw, frames } = this.motion
        this.motion.done += 1
        const t = Math.min(1, this.motion.done / frames)
        if (t === 1) this.motion = null
        await draw(t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2)
      }
      await this.page.evaluate(stepAnimations, FRAME_MS)
      const picture = await this.cdp.send('Page.captureScreenshot', {
        ...{ format: 'jpeg', quality: 95, optimizeForSpeed: true },
      })
      const stdin = this.encoder.stdin
      if (stdin && !stdin.write(Buffer.from(picture.data, 'base64'))) await once(stdin, 'drain')
      this.frame += 1
      this.waiting = this.waiting.filter(({ until, wake }) => {
        if (until > this.frame) return true
        wake()
        return false
      })
    }
  }
}

/** Runs in the page: takes over every CSS animation and transition and moves it on by `ms`. */
function stepAnimations(ms: number): void {
  const holder = window as Window & { __nfTaken?: WeakSet<Animation> }
  const taken = (holder.__nfTaken ??= new WeakSet())
  for (const animation of document.getAnimations()) {
    if (animation.timeline !== document.timeline) continue
    if (!taken.has(animation)) {
      if (animation.playState !== 'running') continue
      taken.add(animation)
      animation.pause()
      animation.currentTime = 0
      continue
    }
    if (animation.playState !== 'paused') continue
    const next = Number(animation.currentTime) + ms
    const end = Number(animation.effect?.getComputedTiming().endTime)
    if (next >= end) animation.finish()
    else animation.currentTime = next
  }
}
