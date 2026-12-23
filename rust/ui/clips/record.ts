import { execFile } from 'node:child_process'
import { access, mkdir } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { expect, test, type Locator, type Page } from '@playwright/test'
import { Film, FPS } from './film'
import { BASE_CSS, GUIDE, README, README_TITLES, type Camera } from './looks'

const execFileAsync = promisify(execFile)

const clipsDir = fileURLToPath(new URL('.', import.meta.url))
const repoRoot = path.resolve(clipsDir, '../../..')
/** The README shows animated pictures, so its clips still have to be converted: see site/README.md. */
const outDirs = {
  guide: path.join(repoRoot, 'site/public/docs/clips'),
  readme: path.join(clipsDir, '../test-results/readme'),
}

/** Each clip belongs to the guide; `playwright.config.ts` films some again for the README. */
const forReadme = () => test.info().project.name === 'readme'
const look = () => (forReadme() ? README : GUIDE)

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
  __nfCam?: Camera
  __nfStep?: number
  /** Fades the caption or the ring out. */
  __nfLeave?: (id: string) => void
}

export async function installCursor(page: Page): Promise<void> {
  await page.clock.install()
  await page.addInitScript((css) => {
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
      style.textContent = css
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
        ;(window as ClipWindow).__nfLeave?.('nf-clip-ring')
        // The guide's label points at the control. The README's words stay until the next step.
        if (document.querySelector('#nf-clip-caption i')) {
          ;(window as ClipWindow).__nfLeave?.('nf-clip-caption')
        }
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
  }, BASE_CSS + look().css)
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

async function showWhole(page: Page): Promise<void> {
  const view = await page.evaluate(() => document.documentElement.dataset.view)
  await moveCamera(page, view === 'popover' ? look().tray : look().whole)
}

async function moveCamera(page: Page, camera: Camera): Promise<void> {
  await page.evaluate((camera) => {
    ;(window as ClipWindow).__nfCam = camera
    document.body.style.transform = `translate(${camera.tx}px, ${camera.ty}px) scale(${camera.s})`
    // Take the new place at once: the first one must not start a camera move.
    void getComputedStyle(document.body).transform
  }, camera)
}

interface Box {
  x: number
  y: number
  width: number
  height: number
}

/** The guide's numbered label. It points at the control. */
async function label(page: Page, text: string, box: Box): Promise<void> {
  await page.evaluate(
    ({ text, box }) => {
      const clip = window as ClipWindow
      clip.__nfStep = (clip.__nfStep ?? 0) + 1
      const caption = document.createElement('div')
      caption.id = 'nf-clip-caption'
      const [number, arrow] = [document.createElement('b'), document.createElement('i')]
      number.textContent = String(clip.__nfStep)
      caption.append(number, text, arrow)
      document.documentElement.append(caption)

      const gap = 26
      const above = box.y + box.height + gap + 80 > window.innerHeight
      const half = caption.offsetWidth / 2
      const middle = box.x + box.width / 2
      const left = Math.min(window.innerWidth - half - 20, Math.max(half + 20, middle))
      caption.classList.add(above ? 'above' : 'below')
      caption.style.left = `${left}px`
      const top = above ? box.y - gap - caption.offsetHeight : box.y + box.height + gap
      caption.style.top = `${Math.max(12, top)}px`
      arrow.style.left = `calc(50% + ${middle - left}px)`
    },
    { text, box },
  )
}

/** The README's large words. They come one after the other. */
async function words(page: Page, text: string, className = ''): Promise<void> {
  await page.evaluate(
    ({ text, className }) => {
      ;(window as ClipWindow).__nfLeave?.('nf-clip-caption')
      const caption = document.createElement('div')
      caption.id = 'nf-clip-caption'
      caption.className = className
      text.split(' ').forEach((word, index) => {
        const span = document.createElement('span')
        span.textContent = word
        span.style.setProperty('--word', String(index))
        caption.append(span)
      })
      document.documentElement.append(caption)
    },
    { text, className },
  )
}

/**
 * Moves the camera to a control and lights it up. `say` names the step.
 * Call it again for the next control: the camera pans there without zooming out.
 */
export async function zoomTo(
  page: Page,
  locator: Locator,
  opts: { scale?: number; say?: string } = {},
): Promise<void> {
  if (!forReadme()) {
    await page.evaluate(() => (window as ClipWindow).__nfLeave?.('nf-clip-caption'))
    if (opts.say) await page.waitForTimeout(220)
  }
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
  const { stage, maxScale, whole, cameraMs } = look()
  const most = Math.min(maxScale, opts.scale ?? 1.7)
  const s = Math.max(whole.s, Math.min(most, (stage.w - 96) / w, (stage.h - 96) / h))
  // Near an edge of the window, the camera shows this much of the desk.
  const desk = 36
  const place = (from: number, size: number, whole: number, middle: number) =>
    from + Math.min(desk, Math.max(size - whole * s - desk, size / 2 - middle * s))
  const tx = place(stage.x, stage.w, vw, x + w / 2)
  const ty = place(stage.y, stage.h, vh, y + h / 2)
  await moveCamera(page, { s, tx, ty })
  if (opts.say && forReadme()) await words(page, opts.say)
  await page.waitForTimeout(cameraMs)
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
  if (opts.say && !forReadme()) {
    await label(page, opts.say, end)
    await page.waitForTimeout(900)
  }
  if (film) posterFrame ||= film.frame + FPS / 2
}

export async function zoomOut(page: Page): Promise<void> {
  await page.evaluate(() => {
    ;(window as ClipWindow).__nfLeave?.('nf-clip-ring')
    ;(window as ClipWindow).__nfLeave?.('nf-clip-caption')
  })
  await showWhole(page)
  await page.waitForTimeout(look().cameraMs)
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
  const dark = await page.evaluate(
    ({ x, y }) => {
      const ring = document.querySelector('#nf-clip-ring:not(.out)')?.getBoundingClientRect()
      return ring && (x < ring.left || x > ring.right || y < ring.top || y > ring.bottom)
    },
    { x, y },
  )
  if (dark) throw new Error('The control is in the dark: call zoomTo first')
  await page.mouse.move(x, y)
  if (forReadme()) await page.evaluate(() => (window as ClipWindow).__nfLeave?.('nf-clip-ring'))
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

/** Chooses from a native list. It opens outside the page, so the clip shows only the choice. */
export async function pick(page: Page, locator: Locator, value: string): Promise<void> {
  await glide(page, locator)
  await page.evaluate(() => {
    ;(window as ClipWindow).__nfLeave?.('nf-clip-ring')
    ;(window as ClipWindow).__nfLeave?.('nf-clip-caption')
  })
  await page.waitForTimeout(250)
  await locator.selectOption(value)
}

export async function typeLike(locator: Locator, text: string): Promise<void> {
  for (const key of text) {
    await locator.pressSequentially(key)
    await locator.page().waitForTimeout(70)
  }
}

/** The README's window at an angle. `t` turns it a little towards the viewer. */
async function pose(page: Page, t: number): Promise<void> {
  await page.evaluate((t) => {
    // The tray window is small and stands in the middle of the page.
    const [x, y, s] =
      document.documentElement.dataset.view === 'popover' ? [330, 60, 1] : [610, 96, 0.76]
    document.body.style.transform = `translate(${x}px, ${y - t * 10}px) perspective(1700px) rotateY(${-34 + t * 9}deg) rotateX(${9 - t * 2}deg) scale(${s})`
  }, t)
}

/** Turns the window slowly while its title is there, then shows it from the front. */
async function openFilm(page: Page): Promise<void> {
  const setTransition = (value: string) =>
    page.evaluate((value) => {
      void getComputedStyle(document.body).transform
      document.body.style.setProperty('transition', value, value ? 'important' : '')
    }, value)
  await setTransition('none')
  await film?.move(2000, (eased) => pose(page, eased))
  await setTransition('')
  await page.evaluate(() => (window as ClipWindow).__nfLeave?.('nf-clip-caption'))
  await page.waitForTimeout(260)
  await page.evaluate(() => document.documentElement.classList.remove('nf-clip-open'))
  await zoomOut(page)
}

/** Goes back to the first picture, so the clip repeats without a cut. */
async function closeFilm(page: Page, title: string): Promise<void> {
  await page.evaluate(() => document.documentElement.classList.add('nf-clip-open'))
  await pose(page, 0)
  await words(page, title, 'title')
  await page.waitForTimeout(look().cameraMs + 500)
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
  const title = forReadme() ? README_TITLES[name] : undefined
  if (title) {
    await page.evaluate(() => document.documentElement.classList.add('nf-clip-open'))
    await words(page, title, 'title still')
    await pose(page, 0)
  }
  await page.evaluate(() => document.documentElement.classList.add('nf-filming'))
  // Let the mark of the last click go away, and the title take its place.
  await page.waitForTimeout(600)

  const outDir = forReadme() ? outDirs.readme : outDirs.guide
  await mkdir(outDir, { recursive: true })
  const ffmpeg = await resolveFfmpeg()
  const mp4Path = path.join(outDir, `${name}.mp4`)
  const colours = 'in_color_matrix=bt601:out_color_matrix=bt709:out_range=tv'
  posterFrame = 0
  film = await Film.start(
    page,
    ffmpeg,
    [
      ...['-vf', `scale=1600:-2:flags=lanczos:${colours},format=yuv420p`],
      ...['-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709'],
      ...['-c:v', 'libx264', '-crf', '23', '-preset', 'slow', '-movflags', '+faststart', '-an'],
      mp4Path,
    ],
    { x: 48, y: look().stage.y + 48 },
  )
  try {
    if (title) await openFilm(page)
    else await page.waitForTimeout(400)
    await body()
    if (title) await closeFilm(page, title)
    await page.waitForTimeout(600)
  } finally {
    await film.stop()
  }
  const { frame: frames } = film
  film = null

  if (!forReadme()) {
    const posterAt = String(Math.min(posterFrame, frames - 1) / FPS)
    const poster = ['-ss', posterAt, '-i', mp4Path, '-frames:v', '1', '-q:v', '3']
    await execFileAsync(ffmpeg, ['-y', ...poster, path.join(outDir, `${name}.jpg`)])
  }

  console.log(`[clip] ${name}: ${(frames / FPS).toFixed(1)} s`)
}
