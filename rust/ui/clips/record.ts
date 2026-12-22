import { execFile } from 'node:child_process'
import { access, mkdir, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { expect, type Locator, type Page } from '@playwright/test'

const execFileAsync = promisify(execFile)

const clipsDir = fileURLToPath(new URL('.', import.meta.url))
const repoRoot = path.resolve(clipsDir, '../../..')
const outDir = path.join(repoRoot, 'site/public/docs/clips')
const framesRoot = path.join(clipsDir, '.frames')

interface ScreencastFrameEvent {
  data: string
  metadata: { timestamp?: number }
  sessionId: number
}

async function resolveFfmpeg(): Promise<string> {
  const bundled = '/opt/homebrew/bin/ffmpeg'
  try {
    await access(bundled)
    return bundled
  } catch {
    return 'ffmpeg'
  }
}

export async function installCursor(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const STYLE_ID = '__nf_clip_cursor_style'
    const CURSOR_ID = '__nf_clip_cursor'
    const setup = () => {
      if (document.getElementById(STYLE_ID)) return
      const style = document.createElement('style')
      style.id = STYLE_ID
      // Notes about the browser preview are not part of the app.
      style.textContent = `
      .nf-mock-only { display: none !important; }
      #${CURSOR_ID} {
        position: fixed;
        left: 0;
        top: 0;
        width: 18px;
        height: 18px;
        margin-left: -9px;
        margin-top: -9px;
        border-radius: 9999px;
        background: rgba(255, 255, 255, 0.96);
        border: 1.5px solid rgba(18, 18, 24, 0.88);
        box-shadow: 0 2px 8px rgba(0, 0, 0, 0.35);
        pointer-events: none;
        z-index: 2147483647;
        transform: translate3d(48px, 48px, 0);
        transition:
          width 80ms ease,
          height 80ms ease,
          margin-left 80ms ease,
          margin-top 80ms ease;
      }
      #${CURSOR_ID}.nf-clip-down {
        width: 14px;
        height: 14px;
        margin-left: -7px;
        margin-top: -7px;
      }
      .nf-clip-ripple {
        position: fixed;
        left: 0;
        top: 0;
        width: 36px;
        height: 36px;
        margin-left: -18px;
        margin-top: -18px;
        border-radius: 9999px;
        border: 2px solid rgba(255, 255, 255, 0.92);
        box-shadow: 0 0 8px rgba(0, 0, 0, 0.28);
        pointer-events: none;
        z-index: 2147483647;
        opacity: 0;
        animation: nf-clip-ripple 350ms ease-out forwards;
      }
      @keyframes nf-clip-ripple {
        from {
          transform: translate3d(var(--nf-x), var(--nf-y), 0) scale(0.4);
          opacity: 0.9;
        }
        to {
          transform: translate3d(var(--nf-x), var(--nf-y), 0) scale(1);
          opacity: 0;
        }
      }
    `
      document.documentElement.appendChild(style)

      let cursor: HTMLDivElement | null = null
      const ensureCursor = () => {
        if (cursor) return cursor
        const existing = document.getElementById(CURSOR_ID)
        if (existing) {
          cursor = existing as HTMLDivElement
          return cursor
        }
        const element = document.createElement('div')
        element.id = CURSOR_ID
        // Append beside <body>, not inside it: the camera transforms <body>,
        // and a transformed ancestor would move and scale the cursor with it.
        document.documentElement.appendChild(element)
        cursor = element
        return element
      }

      const move = (event: MouseEvent) => {
        const element = ensureCursor()
        element.style.transform = `translate3d(${event.clientX}px, ${event.clientY}px, 0)`
      }
      const down = (event: MouseEvent) => {
        const element = ensureCursor()
        element.style.transform = `translate3d(${event.clientX}px, ${event.clientY}px, 0)`
        element.classList.add('nf-clip-down')
        const ripple = document.createElement('div')
        ripple.className = 'nf-clip-ripple'
        ripple.style.setProperty('--nf-x', `${event.clientX}px`)
        ripple.style.setProperty('--nf-y', `${event.clientY}px`)
        ripple.addEventListener('animationend', () => ripple.remove(), { once: true })
        document.documentElement.appendChild(ripple)
      }
      const up = () => {
        cursor?.classList.remove('nf-clip-down')
      }

      ensureCursor()
      window.addEventListener('mousemove', move, true)
      window.addEventListener('mousedown', down, true)
      window.addEventListener('mouseup', up, true)
    }

    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', setup, { once: true })
    } else {
      setup()
    }
  })
}

interface CameraState {
  s: number
  tx: number
  ty: number
}

export async function zoomTo(
  page: Page,
  locator: Locator,
  opts: { scale?: number; ms?: number } = {},
): Promise<void> {
  const requestedScale = opts.scale ?? 1.7
  const ms = opts.ms ?? 700
  await locator.scrollIntoViewIfNeeded()
  const box = await locator.boundingBox()
  if (!box) throw new Error('Cannot zoom to a locator without a bounding box')
  await page.evaluate(
    ({ box, requestedScale, ms }) => {
      const cameraWindow = window as Window & { __nfCam?: CameraState }
      const current: CameraState = cameraWindow.__nfCam ?? { s: 1, tx: 0, ty: 0 }
      const vw = window.innerWidth
      const vh = window.innerHeight
      // Playwright reports the transformed screen box: convert back to body
      // layout coordinates before computing the next camera transform.
      const x = (box.x - current.tx) / current.s
      const y = (box.y - current.ty) / current.s
      const w = box.width / current.s
      const h = box.height / current.s
      const margin = 48
      const fitScale = Math.max(
        1,
        Math.min(requestedScale, (vw - margin * 2) / w, (vh - margin * 2) / h),
      )
      const s = fitScale
      const cx = x + w / 2
      const cy = y + h / 2
      const clamp = (value: number, low: number, high: number) =>
        Math.min(high, Math.max(low, value))
      const tx = clamp(vw / 2 - cx * s, vw - vw * s, 0)
      const ty = clamp(vh / 2 - cy * s, vh - vh * s, 0)
      document.body.style.transformOrigin = '0 0'
      document.body.style.transition = `transform ${ms}ms cubic-bezier(.2,.7,.2,1)`
      document.body.style.transform = `translate(${tx}px, ${ty}px) scale(${s})`
      cameraWindow.__nfCam = { s, tx, ty }
    },
    { box, requestedScale, ms },
  )
  await page.waitForTimeout(ms + 50)
}

export async function zoomOut(page: Page, ms = 700): Promise<void> {
  await page.evaluate((duration) => {
    const cameraWindow = window as Window & { __nfCam?: CameraState }
    document.body.style.transformOrigin = '0 0'
    document.body.style.transition = `transform ${duration}ms cubic-bezier(.2,.7,.2,1)`
    document.body.style.transform = 'translate(0px, 0px) scale(1)'
    cameraWindow.__nfCam = { s: 1, tx: 0, ty: 0 }
  }, ms)
  await page.waitForTimeout(ms + 50)
}

export async function glide(
  page: Page,
  locator: Locator,
  opts: { steps?: number; settleMs?: number } = {},
): Promise<void> {
  const steps = opts.steps ?? 24
  const settleMs = opts.settleMs ?? 250
  await locator.scrollIntoViewIfNeeded()
  const box = await locator.boundingBox()
  if (!box) throw new Error('Cannot glide to a locator without a bounding box')
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps })
  if (settleMs > 0) await page.waitForTimeout(settleMs)
}

export async function clickLike(
  page: Page,
  locator: Locator,
  opts: { settleMs?: number; postMs?: number } = {},
): Promise<void> {
  await glide(page, locator, { settleMs: opts.settleMs })
  await page.mouse.down()
  await page.waitForTimeout(90)
  await page.mouse.up()
  await page.waitForTimeout(opts.postMs ?? 600)
}

export async function typeLike(locator: Locator, text: string): Promise<void> {
  await locator.pressSequentially(text, { delay: 70 })
}

function escapeConcatPath(file: string): string {
  return file.replace(/'/g, "'\\''")
}

export async function record(page: Page, name: string, body: () => Promise<void>): Promise<void> {
  // The start message of the browser preview goes away by itself.
  await expect(page.getByTestId('toast').filter({ hasText: 'Preview mode' })).toHaveCount(0, {
    timeout: 8_000,
  })
  await page.evaluate(() => {
    const cameraWindow = window as Window & { __nfCam?: CameraState }
    document.body.style.transition = 'none'
    document.body.style.transformOrigin = '0 0'
    document.body.style.transform = 'none'
    cameraWindow.__nfCam = { s: 1, tx: 0, ty: 0 }
  })

  const framesDir = path.join(framesRoot, name)
  await rm(framesDir, { recursive: true, force: true })
  await mkdir(framesDir, { recursive: true })

  const frames: Array<{ file: string; t: number }> = []
  const writes: Array<Promise<void>> = []
  let index = 0

  const cdp = await page.context().newCDPSession(page)
  cdp.on('Page.screencastFrame', (event: ScreencastFrameEvent) => {
    const file = path.join(framesDir, `${String(index).padStart(5, '0')}.jpg`)
    index += 1
    frames.push({ file, t: event.metadata.timestamp ?? Date.now() / 1000 })
    writes.push(writeFile(file, Buffer.from(event.data, 'base64')))
    void cdp.send('Page.screencastFrameAck', { sessionId: event.sessionId }).catch(() => undefined)
  })

  await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 92, everyNthFrame: 1 })
  await page.waitForTimeout(400)

  let bodyMs = 0
  let bodyError: unknown = null
  try {
    const started = Date.now()
    await body()
    bodyMs = Date.now() - started
    await page.waitForTimeout(600)
  } catch (error) {
    bodyError = error
  } finally {
    await cdp.send('Page.stopScreencast').catch(() => undefined)
    await Promise.all(writes)
  }

  if (bodyError) {
    await rm(framesDir, { recursive: true, force: true })
    throw bodyError
  }

  try {
    if (frames.length < 10) {
      throw new Error(`Clip ${name}: captured only ${frames.length} frames (need at least 10)`)
    }

    const listLines = ['ffconcat version 1.0']
    frames.forEach((frame, frameIndex) => {
      const next = frames[frameIndex + 1]
      const rawDuration = next ? Math.max(0, next.t - frame.t) : 1.5
      const duration = Math.min(3, Math.max(0.001, rawDuration))
      listLines.push(`file '${escapeConcatPath(frame.file)}'`)
      listLines.push(`duration ${duration.toFixed(6)}`)
    })
    const last = frames[frames.length - 1]
    listLines.push(`file '${escapeConcatPath(last.file)}'`)
    const listPath = path.join(framesDir, 'list.txt')
    await writeFile(listPath, `${listLines.join('\n')}\n`)

    await mkdir(outDir, { recursive: true })
    const ffmpeg = await resolveFfmpeg()
    const mp4Path = path.join(outDir, `${name}.mp4`)
    const posterPath = path.join(outDir, `${name}.jpg`)

    await execFileAsync(
      ffmpeg,
      [
        '-y',
        '-f',
        'concat',
        '-safe',
        '0',
        '-i',
        listPath,
        '-vf',
        'fps=30,scale=1600:-2:flags=lanczos,format=yuv420p',
        '-c:v',
        'libx264',
        '-crf',
        '23',
        '-preset',
        'slow',
        '-movflags',
        '+faststart',
        '-an',
        mp4Path,
      ],
      { maxBuffer: 16 * 1024 * 1024 },
    )

    await execFileAsync(
      ffmpeg,
      ['-y', '-i', last.file, '-vf', 'scale=1600:-2:flags=lanczos', '-q:v', '3', posterPath],
      { maxBuffer: 16 * 1024 * 1024 },
    )

    console.log(
      `[clip] ${name}: body ${(bodyMs / 1000).toFixed(1)}s, ${frames.length} frames -> ${mp4Path}`,
    )
  } finally {
    await rm(framesDir, { recursive: true, force: true })
  }
}
