import { expect, test, type Page } from '@playwright/test'

/*
 * The tray window as the desktop app shows it: the page fills a window of a
 * fixed size and gets its answers from Tauri. The mock backend answers here,
 * and each state changes only the answers it needs.
 */

/** The window on macOS and Linux, and the taller one on Windows (tray/mod.rs). */
const SIZES = [
  { width: 360, height: 520 },
  { width: 360, height: 560 },
]

const LONG_OUTPUT = 'Universal Audio Volt 476 Analog Stereo Output (Living Room)'
const LONG_PROFILE = 'Living room, sofa and both armchairs, curtains closed, December'
const REFUSED =
  "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier."
const START_ERROR =
  'cannot create system audio tap: macOS may be blocking System Audio Recording. Check System Settings > Privacy & Security.'

interface Answers {
  /** Changes to `volume_get`. */
  volume?: Record<string, unknown>
  /** Changes to `audio_status`. */
  audio?: Record<string, unknown>
  /** Changes to `get_correction` settings. */
  correction?: { enabled?: boolean; bypassed?: boolean }
  /** Changes to `apps_state`. */
  apps?: Record<string, unknown>
  outputName?: string
  profileName?: string
  roomMeasured?: boolean
  noOutputs?: boolean
  /** Commands that fail, with their message. */
  fail?: Record<string, string>
}

async function open(page: Page, answers: Answers) {
  await page.addInitScript((given: Answers) => {
    if (given.roomMeasured) {
      const room = { version: 1, name: 'Room', points: 5, activePoints: 5, verifiedAt: Date.now() }
      localStorage.setItem('neutrafi.survey.rooms.v1', JSON.stringify([room]))
    }
    const called: string[] = []
    Object.assign(window, { called })
    let muted: boolean | undefined
    let nextId = 1
    const answer = async (command: string, args?: Record<string, unknown>) => {
      if (command.startsWith('plugin:')) return nextId++
      called.push(command)
      const message = given.fail?.[command]
      if (message) throw { code: 'test', message }
      const { mockInvoke } = (await import(
        /* @vite-ignore */ `${location.origin}/src/lib/mock/index.ts`
      )) as { mockInvoke: (command: string, args?: unknown) => Promise<unknown> }
      if (command === 'volume_toggle_mute') muted = !(muted ?? given.volume?.muted)
      const reply = structuredClone(await mockInvoke(command, args)) as never
      if (command.startsWith('volume_')) {
        return Object.assign(reply, given.volume, muted === undefined ? {} : { muted })
      }
      if (command === 'audio_status') return Object.assign(reply, given.audio)
      if (command === 'apps_state') return Object.assign(reply, given.apps)
      if (command === 'get_correction') {
        const snapshot = reply as { settings: { enabled: boolean }; bypassed: boolean }
        snapshot.settings.enabled = given.correction?.enabled ?? true
        snapshot.bypassed = given.correction?.bypassed ?? false
      }
      if (command === 'outputs_state') {
        const state = reply as {
          activeOutputId: string | null
          devices: Array<{ id: string; name: string }>
        }
        if (given.noOutputs) Object.assign(state, { activeOutputId: null, devices: [] })
        const active = state.devices.find((device) => device.id === state.activeOutputId)
        if (active && given.outputName) active.name = given.outputName
      }
      if (command === 'profile_list' && given.profileName) {
        const list = reply as { activeId: string; profiles: Array<{ id: string; name: string }> }
        for (const profile of list.profiles) {
          if (profile.id === list.activeId) profile.name = given.profileName
        }
      }
      return reply
    }
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        invoke: answer,
        transformCallback: () => nextId++,
        metadata: { currentWindow: { label: 'popover' }, currentWebview: { label: 'popover' } },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => undefined },
    })
  }, answers)
  await page.goto('/?view=popover')
  await expect(page.getByTestId('dense-popover')).toBeVisible()
  await expect(page.getByTestId('popover-output')).not.toContainText('Reading')
}

/**
 * Every control and text in the window, cut to the part that shows. Returns
 * the pairs that lie on each other and the controls that do not get a click at
 * their centre. A control below the fold is scrolled into view first.
 */
async function problems(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    interface Part {
      name: string
      node: Element
      box: { left: number; top: number; right: number; bottom: number }
    }
    const root = document.querySelector('[data-testid="dense-popover"]')!
    const cut = (rect: DOMRect, inside: Element | null) => {
      const box = { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
      for (let up = inside; up; up = up.parentElement) {
        if (getComputedStyle(up).overflowY === 'visible') continue
        const clip = up.getBoundingClientRect()
        box.left = Math.max(box.left, clip.left)
        box.top = Math.max(box.top, clip.top)
        box.right = Math.min(box.right, clip.right)
        box.bottom = Math.min(box.bottom, clip.bottom)
      }
      return box
    }
    const shows = (box: Part['box']) => box.right - box.left > 1.5 && box.bottom - box.top > 1.5
    const CONTROLS = 'button, input, select, [role="slider"], [role="switch"], [role="meter"]'
    const found: string[] = []
    const parts: Part[] = []
    const add = (name: string, node: Element, rect: DOMRect, inside: Element | null) => {
      const box = cut(rect, inside)
      if (shows(box)) parts.push({ name, node, box })
    }
    const nameOf = (node: Element) =>
      node.getAttribute('aria-label') ?? node.textContent?.trim().slice(0, 40) ?? node.tagName
    for (const node of root.querySelectorAll(CONTROLS)) {
      if (node.classList.contains('sr-only')) continue
      add(`[${nameOf(node)}]`, node, node.getBoundingClientRect(), node.parentElement)
    }
    const texts = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    while (texts.nextNode()) {
      const text = texts.currentNode
      const node = text.parentElement!
      if (!text.textContent?.trim() || node.closest('.sr-only, option')) continue
      const range = document.createRange()
      range.selectNodeContents(text)
      add(`"${text.textContent.trim().slice(0, 40)}"`, node, range.getBoundingClientRect(), node)
    }
    // The knob's box is square; its readout sits in the gap of the round dial.
    const SLACK = 2.5
    parts.forEach((a, index) => {
      for (const b of parts.slice(index + 1)) {
        if (a.node.contains(b.node) || b.node.contains(a.node)) continue
        const width = Math.min(a.box.right, b.box.right) - Math.max(a.box.left, b.box.left)
        const height = Math.min(a.box.bottom, b.box.bottom) - Math.max(a.box.top, b.box.top)
        if (width > SLACK && height > SLACK) found.push(`${a.name} lies on ${b.name}`)
      }
    })
    const frame = root.getBoundingClientRect()
    if (frame.width > innerWidth || frame.height > innerHeight) found.push('larger than the window')
    for (const node of root.querySelectorAll(CONTROLS)) {
      if (node.classList.contains('sr-only') || node.getAttribute('role') === 'meter') continue
      node.scrollIntoView({ block: 'nearest' })
      const box = node.getBoundingClientRect()
      const hit = document.elementFromPoint((box.left + box.right) / 2, (box.top + box.bottom) / 2)
      const label = hit?.closest('label')
      if (!hit || !(node.contains(hit) || (label && label.contains(node)))) {
        found.push(`a click on [${nameOf(node)}] reaches ${hit ? nameOf(hit) : 'nothing'}`)
      }
    }
    return found
  })
}

const LIVE = { running: true, sampleRate: 48_000, bufferFrames: 512 }
const MUTED = { muted: true }
const REASON = { adjustable: false, path: 'software' }

const STATES: Record<string, Answers> = {
  'audio running, Neutrafi on': { audio: LIVE },
  'audio running, room measured': { audio: LIVE, roomMeasured: true },
  'Neutrafi off': { audio: LIVE, correction: { enabled: false } },
  'Neutrafi on, audio not running': {},
  'Neutrafi on, start failed': { fail: { start_audio: START_ERROR } },
  'Neutrafi stopped after an error': { audio: { ...LIVE, correctionFaulted: true } },
  bypassed: { audio: LIVE, correction: { bypassed: true } },
  'direct to device': { audio: { steppedAside: true }, correction: { enabled: false } },
  muted: { audio: LIVE, volume: MUTED },
  'muted, audio not running': { volume: MUTED },
  'muted, room measured': { audio: LIVE, volume: MUTED, roomMeasured: true },
  'muted, Neutrafi off': { audio: LIVE, volume: MUTED, correction: { enabled: false } },
  'muted, no volume control': { volume: { ...MUTED, ...REASON } },
  'muted, Neutrafi stopped, long names': {
    audio: { ...LIVE, correctionFaulted: true },
    volume: MUTED,
    outputName: LONG_OUTPUT,
    profileName: LONG_PROFILE,
  },
  'no volume control': { volume: REASON, correction: { enabled: false } },
  'long names': { audio: LIVE, outputName: LONG_OUTPUT, profileName: LONG_PROFILE },
  'no output': { noOutputs: true },
}

for (const size of SIZES) {
  test.describe(`${size.width} x ${size.height}`, () => {
    test.use({ viewport: size })

    for (const [name, answers] of Object.entries(STATES)) {
      test(`Sound tab: ${name}`, async ({ page }) => {
        await open(page, answers)
        if (answers.fail?.start_audio) {
          await page.getByTestId('audio-start').click()
          await expect(page.getByText(START_ERROR)).toBeVisible()
        }
        expect(await problems(page)).toEqual([])
        // The volume controls are never below the fold.
        await page.reload()
        for (const control of [
          page.getByRole('slider', { name: 'Master volume' }),
          page.getByRole('textbox', { name: 'Master volume value' }),
        ]) {
          await expect(control).toBeInViewport({ ratio: 1 })
        }
      })
    }

    test('Sound tab: the everyday states need no scrolling', async ({ page }) => {
      for (const name of ['audio running, Neutrafi on', 'Neutrafi off', 'muted']) {
        await open(page, STATES[name])
        await expect(page.getByRole('button', { name: 'Measure' })).toBeInViewport({ ratio: 1 })
      }
    })

    test('Sound tab: a click on Unmute unmutes', async ({ page }) => {
      await open(page, { audio: LIVE, volume: MUTED })
      const unmute = page.getByRole('button', { name: 'Unmute' })
      await expect(unmute).toBeInViewport({ ratio: 1 })
      const box = (await unmute.boundingBox())!
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
      await expect(unmute).toHaveCount(0)
    })

    test('Sound tab: refused volume and profile changes', async ({ page }) => {
      await open(page, {
        volume: MUTED,
        outputName: LONG_OUTPUT,
        profileName: LONG_PROFILE,
        fail: { volume_set: REFUSED, tray_apply_profile: 'The profile file is damaged.' },
      })
      await page.getByRole('slider', { name: 'Master volume' }).press('ArrowUp')
      const refused = page.getByText(REFUSED)
      await expect(refused).toBeVisible()
      expect(await problems(page)).toEqual([])

      await page.getByTestId('profile-chip').click()
      await page.getByRole('menuitemradio').last().click()
      await expect(page.getByText('The profile file is damaged.')).toBeVisible()
      expect(await problems(page)).toEqual([])
      await refused.scrollIntoViewIfNeeded()
      await expect(refused).toBeInViewport({ ratio: 1 })
    })

    test('Apps tab', async ({ page }) => {
      await open(page, {
        volume: { ...MUTED, ...REASON },
        fail: { apps_set_muted: 'The app closed before its level changed.' },
      })
      await page.getByRole('tab', { name: 'Apps' }).click()
      await expect(page.getByRole('list', { name: 'App levels' })).toBeVisible()
      expect(await problems(page)).toEqual([])
    })

    test('Apps tab: refused changes', async ({ page }) => {
      await open(page, {
        audio: LIVE,
        fail: {
          volume_set: REFUSED,
          apps_set_muted: 'The app closed before its level changed.',
        },
      })
      await page.getByRole('tab', { name: 'Apps' }).click()
      await page.getByRole('slider', { name: 'Everything' }).press('ArrowUp')
      await expect(page.getByText(REFUSED)).toBeVisible()
      await page
        .getByRole('button', { name: /^Mute / })
        .first()
        .click()
      await expect(page.getByText('The app closed before its level changed.')).toBeVisible()
      expect(await problems(page)).toEqual([])
    })

    test('Apps tab: no apps', async ({ page }) => {
      await open(page, { volume: REASON, apps: { apps: [] } })
      await page.getByRole('tab', { name: 'Apps' }).click()
      await expect(page.getByText('No app is playing')).toBeVisible()
      expect(await problems(page)).toEqual([])
    })

    test('Device tab', async ({ page }) => {
      await open(page, {
        audio: LIVE,
        outputName: LONG_OUTPUT,
        fail: { outputs_select_device: START_ERROR },
      })
      await page.getByRole('tab', { name: 'Device' }).click()
      const select = page.getByRole('combobox', { name: 'Output' })
      await expect(select).toBeVisible()
      expect(await problems(page)).toEqual([])
      const other = await select.locator('option:not([disabled])').last().getAttribute('value')
      await select.selectOption(other)
      await expect(page.getByText(START_ERROR)).toBeVisible()
      expect(await problems(page)).toEqual([])
    })

    test('Device tab: change the format', async ({ page }) => {
      await open(page, { audio: LIVE, outputName: LONG_OUTPUT })
      await page.getByRole('tab', { name: 'Device' }).click()
      const rate = page.getByRole('combobox', { name: 'Sample rate', exact: true })
      await rate.selectOption('96000')
      const dialog = page.getByTestId('sample-rate-dialog')
      await expect(dialog.getByRole('button', { name: 'Change' })).toBeInViewport({ ratio: 1 })
      // Outside its rounded panel the window is transparent, and the scrim keeps it so.
      const atCorner = await dialog.evaluate((node) =>
        node.contains(document.elementFromPoint(1, 1)),
      )
      expect(atCorner).toBe(false)
      // Esc closes the dialog, not the window.
      await page.keyboard.press('Escape')
      await expect(dialog).toHaveCount(0)
      const called = () => page.evaluate(() => (window as never as { called: string[] }).called)
      expect(await called()).not.toContain('tray_popover_hide')
      await expect(rate).toHaveValue('48000')

      await rate.selectOption('96000')
      await dialog.getByRole('button', { name: 'Change' }).click()
      await expect(rate).toHaveValue('96000')
      await expect(page.getByText('is now 96.0 kHz')).toBeVisible()
      await page.getByRole('combobox', { name: 'Buffer' }).selectOption('1024')
      expect(await problems(page)).toEqual([])
      await page.keyboard.press('Escape')
      expect(await called()).toContain('tray_popover_hide')
    })

    test('Device tab: no output', async ({ page }) => {
      await open(page, { noOutputs: true })
      await page.getByRole('tab', { name: 'Device' }).click()
      await expect(page.getByText('No stereo output found')).toBeVisible()
      expect(await problems(page)).toEqual([])
    })
  })
}

test('the knob shows its focus ring for the keyboard only', async ({ page }) => {
  await page.setViewportSize(SIZES[0])
  await open(page, { audio: LIVE })
  const knob = page.getByRole('slider', { name: 'Master volume' })
  const ring = knob.locator('circle[stroke="var(--accent-focus)"]')
  const box = (await knob.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 - 20)
  await expect(ring).toHaveCount(0)
  await page.mouse.up()
  await expect(knob).toBeFocused()
  await expect(ring).toHaveCount(0)
  await page.keyboard.press('ArrowUp')
  await expect(ring).toHaveCount(1)
})
