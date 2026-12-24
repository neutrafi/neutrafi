import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
})

test('navigates the top tabs by pointer and keyboard', async ({ page }) => {
  await expect(page.getByRole('tab', { name: 'Home' })).toHaveAttribute('aria-selected', 'true')

  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Calibrate speakers' })).toBeVisible()

  await page.getByRole('tab', { name: 'Home' }).click()
  await page.getByRole('tab', { name: 'Home' }).focus()
  await page.keyboard.press('ArrowRight')
  await expect(page.getByRole('tab', { name: 'Calibrate' })).toHaveAttribute(
    'aria-selected',
    'true',
  )
  await expect(page.getByRole('tab', { name: 'Calibrate' })).toBeFocused()

  await page.keyboard.press('Control+3')
  await expect(page.getByRole('heading', { name: 'EQ', exact: true })).toBeVisible()
  await expect(page.getByRole('tab', { name: 'EQ' })).toHaveAttribute('aria-selected', 'true')

  await page.keyboard.press('Control+7')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()
})

test('volume knob supports keyboard and the editable readout', async ({ page }) => {
  const knob = page.getByRole('slider', { name: 'Master volume' })
  await expect(knob).toHaveAttribute('aria-valuenow', '68')
  await knob.focus()

  await page.keyboard.press('ArrowUp')
  await expect(knob).toHaveAttribute('aria-valuenow', '69')
  await page.keyboard.press('PageUp')
  await expect(knob).toHaveAttribute('aria-valuenow', '74')
  await page.keyboard.press('PageDown')
  await expect(knob).toHaveAttribute('aria-valuenow', '69')
  await page.keyboard.press('End')
  await expect(knob).toHaveAttribute('aria-valuenow', '100')
  await expect(knob).toHaveAttribute('aria-valuetext', '100 percent')
  await page.keyboard.press('Home')
  await expect(knob).toHaveAttribute('aria-valuenow', '0')

  const readout = page.getByRole('textbox', { name: 'Master volume value' })
  await readout.fill('42')
  await expect(knob).toHaveAttribute('aria-valuenow', '0')
  await readout.press('Enter')
  await expect(knob).toHaveAttribute('aria-valuenow', '42')
})

test('bypass keeps Neutrafi on and shows the Bypassed badge', async ({ page }) => {
  // Freeze timers while the pointer is held so a slow assertion under parallel
  // load cannot cross the 600 ms latch threshold and turn the hold into a latch.
  await page.clock.install()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.clock.pauseAt(new Date(Date.now() + 1_000))
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  const switchControl = page.getByRole('switch', { name: 'Neutrafi' })
  await expect(switchControl).toBeChecked()

  const bypass = page.getByTestId('bypass-button')
  await bypass.hover()
  await page.mouse.down()
  await expect(page.getByTestId('status-badge')).toContainText('Bypassed')
  await expect(switchControl).toBeChecked()
  await page.mouse.up()
  await expect(page.getByTestId('status-badge')).toContainText('On · Studio room')
  await expect(switchControl).toBeChecked()
})

test('Space holds a momentary bypass and latches after 600 ms', async ({ page }) => {
  // Click plain text (the Home h1 is visually hidden) so no control has focus.
  await page.getByRole('heading', { name: 'Master volume' }).click()
  // A quick tap must not latch; a 600 ms hold must. Keep both holds short so
  // the assertion time between down/up cannot itself trip the latch.
  await page.keyboard.down('Space')
  await page.keyboard.up('Space')
  await expect(page.getByTestId('status-badge')).toContainText('On · Studio room')

  await page.keyboard.down('Space')
  await page.waitForTimeout(700)
  await expect(page.getByTestId('status-badge')).toContainText('Bypassed')
  await expect(page.getByTestId('switch-status')).toContainText('Bypassed')
  await expect(page.getByRole('switch', { name: 'Neutrafi' })).toBeChecked()
  await page.keyboard.up('Space')
  await expect(page.getByTestId('status-badge')).toContainText('Bypassed')
})

test('appearance changes persist across reload', async ({ page }) => {
  await page.getByRole('tab', { name: 'Settings' }).click()
  await expect(page.getByTestId('settings-appearance')).toBeVisible()

  await page.getByRole('button', { name: 'Dark', exact: true }).click()
  await page.getByRole('button', { name: 'Amber accent' }).click()
  const contrast = page.getByTestId('contrast-slider')
  await contrast.fill('60')

  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'dark')
  await expect(page.locator('html')).toHaveAttribute('data-contrast', '60')
  await expect(page.getByRole('button', { name: 'Amber accent' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )

  await page.reload()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
  await expect(page.locator('html')).toHaveAttribute('data-contrast', '60')
  await expect(page.getByTestId('status-badge')).toBeVisible()

  await page.getByRole('tab', { name: 'Settings' }).click()
  await expect(page.getByRole('button', { name: 'Amber accent' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByTestId('contrast-slider')).toHaveValue('60')
})

test('the dense popover renders at 360 by 520 with live controls', async ({ page }) => {
  await page.goto('/popover')
  const popover = page.getByTestId('dense-popover')
  await expect(popover).toBeVisible()
  const box = await popover.boundingBox()
  expect(box?.width).toBeCloseTo(360, 0)
  expect(box?.height).toBeCloseTo(520, 0)

  await expect(page.getByRole('slider', { name: 'Master volume' })).toBeVisible()
  await expect(page.getByRole('switch', { name: 'Neutrafi' })).toBeChecked()
  await expect(page.getByRole('button', { name: /Hold to bypass/i })).toBeVisible()
  // No live level meters and no fake bass/tilt sliders: only wired controls.
  await expect(page.getByRole('meter', { name: 'Left output level' })).toHaveCount(0)
  await expect(page.getByRole('slider', { name: 'Bass' })).toHaveCount(0)
  await expect(page.getByRole('meter', { name: 'Headroom' })).toBeVisible()
  await expect(page.getByText('No room measured yet')).toBeVisible()

  await page.getByRole('slider', { name: 'Master volume' }).focus()
  await page.keyboard.press('ArrowUp')
  await expect(page.getByRole('slider', { name: 'Master volume' })).toHaveAttribute(
    'aria-valuenow',
    '69',
  )
})

test('query-string popover view also renders', async ({ page }) => {
  await page.goto('/?view=popover')
  await expect(page.getByTestId('dense-popover')).toBeVisible()
})

test('Home fits 1280x800 without scrolling and shows the core controls', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  const scroll = await page.evaluate(() => ({
    doc: document.documentElement.scrollHeight,
    inner: window.innerHeight,
    main:
      document.querySelector('main')!.scrollHeight - document.querySelector('main')!.clientHeight,
  }))
  expect(scroll.doc).toBeLessThanOrEqual(scroll.inner)
  expect(scroll.main).toBeLessThanOrEqual(0)
  for (const locator of [
    page.getByRole('slider', { name: 'Master volume' }),
    page.getByRole('switch', { name: 'Neutrafi' }),
    page.getByTestId('bypass-button'),
    page.getByRole('button', { name: /Studio room/ }),
    page.getByRole('button', { name: 'Measure', exact: true }),
  ]) {
    await expect(locator).toBeInViewport({ ratio: 1 })
  }
  // One main switch: no A/B button, no duplicate key chip, one Measure.
  await expect(page.getByRole('button', { name: 'A/B' })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Measure', exact: true })).toHaveCount(1)
})

test('the popover fits 360x520 with nothing clipped', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 520 })
  await page.goto('/popover')
  await expect(page.getByTestId('dense-popover')).toBeVisible()
  const scroll = await page.evaluate(() => ({
    h: document.documentElement.scrollHeight,
    w: document.documentElement.scrollWidth,
  }))
  expect(scroll.h).toBeLessThanOrEqual(520)
  expect(scroll.w).toBeLessThanOrEqual(360)
  for (const locator of [
    page.getByRole('slider', { name: 'Master volume' }),
    page.getByRole('switch', { name: 'Neutrafi' }),
    page.getByTestId('bypass-button'),
    page.getByRole('meter', { name: 'Headroom' }),
    page.getByRole('button', { name: /^(Verify|Measure)$/ }),
    page.getByRole('list', { name: 'Signal path' }),
    page.getByRole('button', { name: 'Settings', exact: true }),
  ]) {
    await expect(locator).toBeInViewport({ ratio: 1 })
  }
})

test('B holds a momentary bypass, latches after 600 ms and B again restores', async ({ page }) => {
  // Click plain text (the Home h1 is visually hidden) so no control has focus.
  await page.getByRole('heading', { name: 'Master volume' }).click()
  await page.keyboard.down('b')
  await expect(page.getByTestId('status-badge')).toContainText('Bypassed')
  await page.keyboard.up('b')
  await expect(page.getByTestId('status-badge')).toContainText('On · Studio room')

  await page.keyboard.down('b')
  await page.waitForTimeout(700)
  await page.keyboard.up('b')
  await expect(page.getByTestId('status-badge')).toContainText('Bypassed')
  await expect(page.getByTestId('bypass-button')).toContainText('press to restore')
  await expect(page.getByRole('switch', { name: 'Neutrafi' })).toBeChecked()

  await page.keyboard.press('b')
  await expect(page.getByTestId('status-badge')).toContainText('On · Studio room')
})

test('hold to bypass is operable from the keyboard and announces its state', async ({ page }) => {
  const bypass = page.getByTestId('bypass-button')
  await expect(bypass).toHaveAttribute('aria-keyshortcuts', 'B')
  await bypass.focus()
  await page.keyboard.down('Space')
  await expect(bypass).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByTestId('switch-status')).toHaveText('Bypassed · Original sound')
  await page.keyboard.up('Space')
  await expect(bypass).toHaveAttribute('aria-pressed', 'false')
  await expect(page.getByTestId('switch-status')).toContainText('On · Studio room')
})

test('the status toast docks into the signal strip and auto-dismisses', async ({ page }) => {
  const toast = page.getByTestId('toast')
  await expect(toast).toContainText('Preview mode')
  const position = await toast.evaluate((node) => getComputedStyle(node).position)
  expect(position).not.toBe('fixed')
  await expect(page.getByLabel(/Signal path:/).getByTestId('toast')).toBeVisible()
  await expect(toast).toBeEmpty({ timeout: 8_000 })
})
