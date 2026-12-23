import { execFile } from 'node:child_process'
import { access, mkdir } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { expect, type Locator, type Page } from '@playwright/test'
import { Film, FPS } from './film'

const execFileAsync = promisify(execFile)

const clipsDir = fileURLToPath(new URL('.', import.meta.url))
const repoRoot = path.resolve(clipsDir, '../../..')
const outDir = path.join(repoRoot, 'site/public/docs/clips')

async function resolveFfmpeg(): Promise<string> {
  const bundled = '/opt/homebrew/bin/ffmpeg'
  try {
    await access(bundled)
    return bundled
  } catch {
    return 'ffmpeg'
  }
}

/** A measured room, so the app does not ask for a first measurement. */
export async function haveRoom(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const room = {
      ...{ version: 1, name: 'Studio room', profileId: 'studio-room', points: 5, activePoints: 5 },
      ...{ verifiedAt: Date.now(), rmsDb: 1.6, rt60S: 0.31, latencyMs: 12, safetyGainDb: -4 },
      stale: false,
    }
    localStorage.setItem('neutrafi.survey.rooms.v1', JSON.stringify([room]))
  })
}

type ClipWindow = Window & {
  __nfCam?: CameraState
  __nfStep?: number
  /** Fades the caption or the ring out. */
  __nfLeave?: (id: string) => void
}

export async function installCursor(page: Page): Promise<void> {
  await page.clock.install()
  await page.addInitScript(() => {
    // The app measures itself while the camera is zoomed in. It gets the numbers of an unzoomed
    // window, so what it draws and what it drags stay in place.
    const get = (name: 'clientX' | 'clientY') =>
      Object.getOwnPropertyDescriptor(MouseEvent.prototype, name)!.get as () => number
    const [screenX, screenY] = [get('clientX'), get('clientY')]
    const screenRect = Element.prototype.getBoundingClientRect
    const camera = () =>
      new DOMMatrix(document.body ? getComputedStyle(document.body).transform : '')
    Object.defineProperty(MouseEvent.prototype, 'clientX', {
      get(this: MouseEvent) {
        const { a, e } = camera()
        return (screenX.call(this) - e) / a
      },
    })
    Object.defineProperty(MouseEvent.prototype, 'clientY', {
      get(this: MouseEvent) {
        const { d, f } = camera()
        return (screenY.call(this) - f) / d
      },
    })
    Element.prototype.getBoundingClientRect = function () {
      // The camera moves the body and nothing around it.
      if (!document.body?.contains(this)) return screenRect.call(this)
      const { a, d, e, f } = camera()
      const { x, y, width, height } = screenRect.call(this)
      return new DOMRect((x - e) / a, (y - f) / d, width / a, height / d)
    }

    const STYLE_ID = '__nf_clip_cursor_style'
    const CURSOR_ID = '__nf_clip_cursor'
    const setup = () => {
      if (document.getElementById(STYLE_ID)) return
      const style = document.createElement('style')
      style.id = STYLE_ID
      // Notes about the browser preview are not part of the app.
      style.textContent = `
      .nf-mock-only { display: none !important; }
      /* The app scrolls inside its own panes. A zoomed page must not scroll as a whole. */
      html {
        height: 100%;
        overflow: clip !important;
        background: radial-gradient(120% 90% at 50% 0%, #3a3a3a, #161616 60%, #0c0c0c) !important;
      }
      /* The app is a window on a desk, and the camera moves over it. */
      html:not([data-view='popover']) body {
        overflow: clip;
        height: 100vh;
        border-radius: 16px;
        background: var(--nf-color-surface-base);
        box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.16), 0 30px 90px rgba(0, 0, 0, 0.7);
      }
      /* Fixed: a zoomed body would let the browser scroll the page to an opened list. */
      html.nf-filming body {
        position: fixed;
        inset: 0;
        transform-origin: 0 0;
        transition: transform 900ms cubic-bezier(0.5, 0, 0.12, 1);
      }
      #${CURSOR_ID} {
        position: fixed;
        left: -3px;
        top: -2px;
        width: 30px;
        height: 30px;
        filter: drop-shadow(0 2px 5px rgba(0, 0, 0, 0.55));
        pointer-events: none;
        z-index: 2147483647;
        transform: translate3d(48px, 48px, 0);
      }
      #${CURSOR_ID} svg {
        display: block;
        width: 100%;
        height: 100%;
        transform-origin: 10% 7%;
        transition: transform 90ms ease;
      }
      #${CURSOR_ID}.nf-clip-down svg {
        transform: scale(0.82);
      }
      #nf-clip-caption {
        position: fixed;
        left: 50%;
        display: flex;
        align-items: center;
        gap: 14px;
        max-width: 880px;
        padding: 11px 26px 11px 11px;
        border-radius: 999px;
        background: rgba(20, 20, 20, 0.94);
        box-shadow:
          0 0 0 1px rgba(255, 255, 255, 0.22),
          0 14px 44px rgba(0, 0, 0, 0.6);
        color: #fff;
        font: 600 25px/1.25 'Inter Variable', Inter, system-ui, sans-serif;
        letter-spacing: -0.012em;
        white-space: nowrap;
        pointer-events: none;
        z-index: 2147483646;
        transform: translateX(-50%);
        animation: nf-clip-caption 420ms cubic-bezier(0.2, 0.7, 0.2, 1) both;
      }
      #nf-clip-caption.out, #nf-clip-ring.out {
        animation: nf-clip-out 200ms ease-in both;
      }
      @keyframes nf-clip-out {
        to {
          opacity: 0;
        }
      }
      #nf-clip-caption b {
        display: grid;
        place-items: center;
        width: 40px;
        height: 40px;
        border-radius: 50%;
        background: #fff;
        color: #111;
        font-size: 21px;
        font-weight: 700;
      }
      @keyframes nf-clip-caption {
        from {
          opacity: 0;
          transform: translate(-50%, 12px);
        }
      }
      #nf-clip-ring {
        position: fixed;
        box-shadow:
          0 0 0 2.5px rgba(255, 255, 255, 0.9),
          0 0 26px 4px rgba(255, 255, 255, 0.22);
        pointer-events: none;
        z-index: 2147483645;
        animation: nf-clip-ring 420ms cubic-bezier(0.2, 0.7, 0.2, 1) both;
      }
      @keyframes nf-clip-ring {
        from {
          opacity: 0;
          transform: scale(1.08);
        }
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
        animation: nf-clip-ripple 450ms ease-out forwards;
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
        element.innerHTML =
          '<svg viewBox="0 0 30 30"><path d="M3 2v21.2l5.3-5 3.5 8.2 4.2-1.8-3.5-8.1h7.4z" fill="#fff" stroke="#111" stroke-width="1.8" stroke-linejoin="round"/></svg>'
        // Append beside <body>, not inside it: the camera transforms <body>,
        // and a transformed ancestor would move and scale the cursor with it.
        document.documentElement.appendChild(element)
        cursor = element
        return element
      }

      ;(window as ClipWindow).__nfLeave = (id) => {
        const element = document.getElementById(id)
        if (!element || element.classList.contains('out')) return
        element.classList.add('out')
        element.addEventListener('animationend', () => element.remove(), { once: true })
      }

      const move = (event: MouseEvent) => {
        const element = ensureCursor()
        element.style.transform = `translate3d(${screenX.call(event)}px, ${screenY.call(event)}px, 0)`
      }
      const down = (event: MouseEvent) => {
        const element = ensureCursor()
        element.style.transform = `translate3d(${screenX.call(event)}px, ${screenY.call(event)}px, 0)`
        element.classList.add('nf-clip-down')
        const ripple = document.createElement('div')
        ripple.className = 'nf-clip-ripple'
        ripple.style.setProperty('--nf-x', `${screenX.call(event)}px`)
        ripple.style.setProperty('--nf-y', `${screenY.call(event)}px`)
        ripple.addEventListener('animationend', () => ripple.remove(), { once: true })
        document.documentElement.appendChild(ripple)
      }
      const up = () => {
        cursor?.classList.remove('nf-clip-down')
      }

      ensureCursor()
      // Pointer events: a fader stops the mouse events while it is dragged.
      window.addEventListener('pointermove', move, true)
      window.addEventListener('pointerdown', down, true)
      window.addEventListener('pointerup', up, true)
    }

    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', setup, { once: true })
    } else {
      setup()
    }
  })
}

/**
 * Opens the app on Home with system audio running, then on `tab`. A room is measured already,
 * except on Calibrate, where the clips show a first measurement.
 */
export async function openApp(page: Page, tab?: string): Promise<void> {
  await installCursor(page)
  if (tab !== 'Calibrate') await haveRoom(page)
  await page.goto('/')
  await startAudio(page)
  if (tab) await page.getByRole('tab', { name: tab }).click()
}

async function startAudio(page: Page): Promise<void> {
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
}

interface CameraState {
  s: number
  tx: number
  ty: number
}

const CAMERA_MS = 950
/** The whole window, with a piece of the desk around it. */
const WHOLE: CameraState = { s: 0.92, tx: 48, ty: 30 }
/** The tray window is small, so the camera starts closer. */
const TRAY: CameraState = { s: 1.35, tx: -210, ty: -131 }

async function showWhole(page: Page): Promise<void> {
  const view = await page.evaluate(() => document.documentElement.dataset.view)
  await moveCamera(page, view === 'popover' ? TRAY : WHOLE)
}

async function moveCamera(page: Page, camera: CameraState): Promise<void> {
  await page.evaluate((camera) => {
    ;(window as ClipWindow).__nfCam = camera
    document.body.style.transform = `translate(${camera.tx}px, ${camera.ty}px) scale(${camera.s})`
  }, camera)
}

/** Shows the next numbered step on the clip, at the bottom unless the control is there. */
export async function say(page: Page, text: string, atTop = false): Promise<void> {
  await page.evaluate(
    ({ text, atTop }) => {
      const clip = window as ClipWindow
      clip.__nfStep = (clip.__nfStep ?? 0) + 1
      clip.__nfLeave?.('nf-clip-caption')
      const caption = document.createElement('div')
      caption.id = 'nf-clip-caption'
      caption.style[atTop ? 'top' : 'bottom'] = '26px'
      const number = document.createElement('b')
      number.textContent = String(clip.__nfStep)
      caption.append(number, text)
      document.documentElement.appendChild(caption)
    },
    { text, atTop },
  )
}

/**
 * Moves the camera to a control and puts a ring around it. `say` names the step.
 * Call it again for the next control: the camera pans there without zooming out.
 */
export async function zoomTo(
  page: Page,
  locator: Locator,
  opts: { scale?: number; say?: string } = {},
): Promise<void> {
  await bringIntoView(locator)
  const box = await locator.boundingBox()
  if (!box) throw new Error('Cannot zoom to a locator without a bounding box')
  const radius = await locator.evaluate((node) => parseFloat(getComputedStyle(node).borderRadius))
  const now = await page.evaluate(() => {
    ;(window as ClipWindow).__nfLeave?.('nf-clip-ring')
    const camera = (window as ClipWindow).__nfCam ?? { s: 1, tx: 0, ty: 0 }
    return { camera, vw: window.innerWidth, vh: window.innerHeight }
  })
  const { camera, vw, vh } = now
  // Playwright reports the box on the screen: convert it back to the window's own coordinates.
  const [w, h] = [box.width / camera.s, box.height / camera.s]
  const [x, y] = [(box.x - camera.tx) / camera.s, (box.y - camera.ty) / camera.s]
  const s = Math.max(1, Math.min(opts.scale ?? 1.7, (vw - 96) / w, (vh - 96) / h))
  // Near an edge of the window, the camera shows this much of the desk.
  const desk = 36
  const place = (view: number, middle: number) =>
    Math.min(desk, Math.max(view - view * s - desk, view / 2 - middle * s))
  const [tx, ty] = [place(vw, x + w / 2), place(vh, y + h / 2)]
  await moveCamera(page, { s, tx, ty })
  if (opts.say) await say(page, opts.say, (y + h) * s + ty > vh - 200)
  await page.waitForTimeout(CAMERA_MS)
  const end = await locator.boundingBox()
  if (!end) return
  await page.evaluate(
    ({ end, radius }) => {
      const gap = 6
      document.getElementById('nf-clip-ring')?.remove()
      const ring = document.createElement('div')
      ring.id = 'nf-clip-ring'
      Object.assign(ring.style, {
        left: `${end.x - gap}px`,
        top: `${end.y - gap}px`,
        width: `${end.width + gap * 2}px`,
        height: `${end.height + gap * 2}px`,
        borderRadius: `${radius + gap}px`,
      })
      document.documentElement.appendChild(ring)
    },
    { end, radius: Math.min(radius || 8, 999) * s },
  )
  if (film) posterFrame ||= film.frame + FPS / 2
}

export async function zoomOut(page: Page): Promise<void> {
  await page.evaluate(() => {
    ;(window as ClipWindow).__nfLeave?.('nf-clip-ring')
    ;(window as ClipWindow).__nfLeave?.('nf-clip-caption')
  })
  await showWhole(page)
  await page.waitForTimeout(CAMERA_MS)
}

/** Scrolls the pane until the control is in view, at a speed the eye can follow. */
async function bringIntoView(locator: Locator): Promise<void> {
  if (!film) return locator.scrollIntoViewIfNeeded()
  const pane = await locator.evaluateHandle((node) => {
    let parent = node.parentElement
    while (parent && !/auto|scroll/.test(getComputedStyle(parent).overflowY)) {
      parent = parent.parentElement
    }
    return parent
  })
  const way = await locator.evaluate((node, pane) => {
    if (!pane) return null
    const [box, view] = [node.getBoundingClientRect(), pane.getBoundingClientRect()]
    const [top, bottom] = [Math.max(view.top, 0), Math.min(view.bottom, window.innerHeight)]
    if (box.top >= top && box.bottom <= bottom) return null
    const by = (box.top + box.bottom) / 2 - (view.top + view.bottom) / 2
    const end = pane.scrollHeight - pane.clientHeight
    return { from: pane.scrollTop, to: Math.min(end, Math.max(0, pane.scrollTop + by)) }
  }, pane)
  if (way && Math.abs(way.to - way.from) > 1) {
    const { from, to } = way
    await film.move(Math.min(1100, 450 + Math.abs(to - from) * 0.6), (eased) =>
      pane.evaluate(
        (pane, top) => pane?.scrollTo({ top, behavior: 'instant' }),
        from + (to - from) * eased,
      ),
    )
  }
  await locator.scrollIntoViewIfNeeded()
}

export async function glide(
  page: Page,
  locator: Locator,
  opts: { settleMs?: number } = {},
): Promise<void> {
  const settleMs = opts.settleMs ?? 250
  await bringIntoView(locator)
  const box = await locator.boundingBox()
  if (!box) throw new Error('Cannot glide to a locator without a bounding box')
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2]
  const view = page.viewportSize()
  if (view && (x < 0 || y < 0 || x > view.width || y > view.height)) {
    throw new Error('The control is outside the picture: call zoomTo first')
  }
  await page.mouse.move(x, y)
  // The pointer has arrived, so the ring has done its work.
  await page.evaluate(() => (window as ClipWindow).__nfLeave?.('nf-clip-ring'))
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
  for (const key of text) {
    await locator.pressSequentially(key)
    await locator.page().waitForTimeout(70)
  }
}

/** The clip being filmed. */
let film: Film | null = null
/** When the first control had its ring: that frame is the clip's picture. */
let posterFrame = 0

export async function record(page: Page, name: string, body: () => Promise<void>): Promise<void> {
  // The start message of the browser preview goes away by itself.
  await expect(page.getByTestId('toast').filter({ hasText: 'Preview mode' })).toHaveCount(0, {
    timeout: 8_000,
  })
  await showWhole(page)
  await page.evaluate(() => document.documentElement.classList.add('nf-filming'))

  await mkdir(outDir, { recursive: true })
  const ffmpeg = await resolveFfmpeg()
  const mp4Path = path.join(outDir, `${name}.mp4`)
  const colours = 'in_color_matrix=bt601:out_color_matrix=bt709:out_range=tv'
  posterFrame = 0
  film = await Film.start(page, ffmpeg, [
    ...['-vf', `scale=1600:-2:flags=lanczos:${colours},format=yuv420p`],
    ...['-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709'],
    ...['-c:v', 'libx264', '-crf', '23', '-preset', 'slow', '-movflags', '+faststart', '-an'],
    mp4Path,
  ])
  try {
    await page.waitForTimeout(400)
    await body()
    await page.waitForTimeout(600)
  } finally {
    await film.stop()
  }
  const { frame: frames } = film
  film = null

  const posterAt = String(Math.min(posterFrame, frames - 1) / FPS)
  const poster = ['-ss', posterAt, '-i', mp4Path, '-frames:v', '1', '-q:v', '3']
  await execFileAsync(ffmpeg, ['-y', ...poster, path.join(outDir, `${name}.jpg`)])

  console.log(`[clip] ${name}: ${(frames / FPS).toFixed(1)} s`)
}
