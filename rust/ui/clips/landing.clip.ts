import { readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Browser, type Locator, type Page } from '@playwright/test'

/** The pictures of the website and the README, taken from the real UI. */

const repo = fileURLToPath(new URL('../../..', import.meta.url))
const landing = path.join(repo, 'site/public/landing')
const SCHEMES = ['dark', 'light'] as const

const room = {
  ...{ version: 1, name: 'Studio room', profileId: 'studio-room', points: 5, activePoints: 5 },
  ...{ verifiedAt: Date.now(), rmsDb: 1.6, rt60S: 0.31, latencyMs: 12, safetyGainDb: -4 },
  stale: false,
}

async function open(browser: Browser, scheme: 'dark' | 'light', width: number, height: number) {
  const context = await browser.newContext({
    baseURL: 'http://127.0.0.1:4174',
    ...{ viewport: { width, height }, deviceScaleFactor: 2, colorScheme: scheme },
  })
  await context.addInitScript((saved) => {
    localStorage.setItem('neutrafi.survey.rooms.v1', JSON.stringify([saved]))
  }, room)
  return context.newPage()
}

async function saveWebp(
  page: Page,
  target: Page | Locator,
  name: string,
  scale = 1,
): Promise<void> {
  const png = (await target.screenshot({ omitBackground: true })).toString('base64')
  const input = { source: png, scale }
  const webp = await page.evaluate(async ({ source, scale }) => {
    const image = new Image()
    image.src = `data:image/png;base64,${source}`
    await image.decode()
    const canvas = document.createElement('canvas')
    canvas.width = image.naturalWidth * scale
    canvas.height = image.naturalHeight * scale
    const context = canvas.getContext('2d')
    if (context) context.imageSmoothingQuality = 'high'
    context?.drawImage(image, 0, 0, canvas.width, canvas.height)
    return canvas.toDataURL('image/webp', 0.88)
  }, input)
  await writeFile(path.join(landing, `${name}.webp`), webp.split(',')[1], 'base64')
}

for (const scheme of SCHEMES) {
  test(`landing window ${scheme}`, async ({ browser }) => {
    const page = await open(browser, scheme, 1180, 820)
    await page.goto('/')
    await page.getByTestId('audio-start').click()
    await expect(page.getByTestId('audio-start')).toHaveCount(0)
    await page.getByText('Preview mode').evaluate((hint) => hint.remove())
    await page.waitForTimeout(1_000)
    await saveWebp(page, page, `window-${scheme}`)
    // Phones load this one.
    await saveWebp(page, page, `window-${scheme}-small`, 0.5)
    await page.context().close()
  })

  test(`landing popover ${scheme}`, async ({ browser }) => {
    const page = await open(browser, scheme, 360, 560)
    await page.goto('/popover')
    const panel = page.getByRole('group', { name: 'Neutrafi menu-bar popover' })
    await panel.getByRole('button', { name: 'Start', exact: true }).click()
    await expect(panel).not.toContainText('Not running')
    await page.waitForTimeout(1_000)
    await saveWebp(page, panel, `popover-${scheme}`)
    await page.context().close()
  })
}

const BANNERS = [
  { file: 'docs/assets/readme-header.png', width: 1280, height: 490, scale: 2, title: 54 },
  { file: 'docs/assets/social-preview.png', width: 1280, height: 640, scale: 1, title: 66 },
  { file: 'site/public/og-image.png', width: 1200, height: 630, scale: 1, title: 62 },
]

for (const banner of BANNERS) {
  test(`banner ${path.basename(banner.file)}`, async ({ browser }) => {
    const context = await browser.newContext({
      viewport: { width: banner.width, height: banner.height },
      ...{ deviceScaleFactor: banner.scale, colorScheme: 'dark' },
    })
    const page = await context.newPage()
    // The UI brings the fonts and the app mark.
    await page.goto('http://127.0.0.1:4174/')
    await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeAttached()
    const pictures = await Promise.all(
      ['window-dark', 'plugin', 'phone-target-dark'].map(async (name) => {
        const image = await readFile(path.join(landing, `${name}.webp`))
        return `data:image/webp;base64,${image.toString('base64')}`
      }),
    )
    await page.evaluate(
      async ({ pictures: [app, plugin, phone], title, width }) => {
        const mark = document.querySelector('header svg')?.outerHTML ?? ''
        const waves = Array.from({ length: 9 }, (_, wave) => {
          const points = Array.from({ length: 81 }, (_, step) => {
            const x = step / 80
            const y =
              0.32 +
              0.13 * Math.sin(x * 6.3 + wave * 0.42) * Math.sin(x * 3.1 + 0.6) +
              0.03 * (wave - 4) * Math.cos(x * 5)
            return `${(x * 1000).toFixed(1)},${(y * 500).toFixed(1)}`
          })
          const opacity = wave === 4 ? 0.26 : 0.1
          return `<polyline points="${points.join(' ')}" fill="none" stroke="#fff" stroke-opacity="${opacity}" vector-effect="non-scaling-stroke"/>`
        }).join('')
        const shot = (src: string, style: string) =>
          `<img src="${src}" alt="" style="position:absolute;border:1px solid #ffffff2e;box-shadow:0 20px 60px #000c;${style}">`
        const pill =
          'display:flex;align-items:center;border:1px solid #ffffff2e;background:#121212;border-radius:99px;'
        document.documentElement.style.cssText = 'background:#000'
        document.body.style.cssText = 'background:#000;margin:0;overflow:hidden'
        document.body.innerHTML = `
          <div style="position:fixed;inset:0;background:#000;color:#fff;overflow:hidden;font-family:Inter,sans-serif">
            <svg viewBox="0 0 1000 500" preserveAspectRatio="none" style="position:absolute;inset:0;width:100%;height:100%">${waves}</svg>
            <div style="position:relative;display:flex;flex-direction:column;align-items:center;padding-top:${title * 0.56}px">
              <div style="display:flex;gap:12px;align-items:center">
                <span id="brand" style="${pill}gap:10px;padding:6px 16px 6px 8px;font:500 16px 'JetBrains Mono',monospace">${mark}Neutrafi</span>
                <span style="${pill}gap:8px;padding:5px 13px 5px 6px;font:400 12px 'JetBrains Mono',monospace;color:#b3b3b3"><b style="background:#3d3400;color:#ffd60a;border-radius:99px;padding:4px 9px;font-weight:600">ALPHA</b>Open source · macOS, Windows, Linux</span>
              </div>
              <h1 style="margin:${title * 0.36}px 0 0;font:600 ${title}px/1.1 Inter,sans-serif;letter-spacing:-.03em">One Correction for everything you play.</h1>
              <p style="margin:${title * 0.24}px 0 0;font:400 17px Inter,sans-serif;color:#a6a6a6">System-wide EQ with room and headphone correction · CLAP plugin · Phone as mic</p>
            </div>
            ${shot(app, `left:${width * 0.215}px;top:46%;width:${width * 0.57}px;border-radius:18px`)}
            ${shot(plugin, `left:${width * 0.035}px;top:59%;width:${width * 0.32}px;border-radius:10px`)}
            ${shot(phone, `right:${width * 0.05}px;top:51%;width:${width * 0.175}px;border-radius:28px`)}
            <div style="position:absolute;inset:auto 0 0;height:16%;background:linear-gradient(#0000,#000c)"></div>
          </div>`
        const icon = document.querySelector<SVGElement>('#brand svg')
        if (icon) icon.style.cssText = 'width:24px;height:24px'
        await document.fonts.ready
        await Promise.all([...document.images].map((image) => image.decode()))
      },
      { pictures, title: banner.title, width: banner.width },
    )
    await page.waitForTimeout(300)
    await page.screenshot({ path: path.join(repo, banner.file) })
    await context.close()
  })
}
