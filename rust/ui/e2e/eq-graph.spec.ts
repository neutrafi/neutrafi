import { expect, test, type Page } from '@playwright/test'

const calls = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __nfSetSettingsCalls?: number }).__nfSetSettingsCalls ?? 0,
  )

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByTestId('eq-graph')).toBeVisible()
})

test('double-click empty graph adds a peaking band and selects it', async ({ page }) => {
  await expect(page.getByTestId('eq-inspector')).toContainText('No bands yet')
  const box = (await page.getByTestId('eq-graph').boundingBox())!
  await page.mouse.dblclick(box.x + box.width * 0.5, box.y + box.height * 0.3)
  await expect(page.getByTestId('eq-node-0')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Band 1' })).toBeVisible()
  await expect(page.getByLabel('Type')).toContainText('Peaking')
  // Above the 0 dB line, so a boost.
  const gain = Number(await page.getByLabel('Gain (dB)').inputValue())
  expect(gain).toBeGreaterThan(2)
})

test('dragging a node changes the band and hits the apply API once, on release', async ({
  page,
}) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  const node = page.getByTestId('eq-node-0')
  await expect(node).toBeVisible()
  await expect(page.getByLabel('Frequency (Hz)')).toHaveValue('1000')
  const before = await calls(page)
  const box = (await node.boundingBox())!
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down()
  await page.mouse.move(cx + 60, cy - 40, { steps: 6 })
  await page.mouse.move(cx + 120, cy - 70, { steps: 6 })
  // Live: the inspector follows before release, with no engine call yet.
  await expect(page.getByLabel('Gain (dB)')).not.toHaveValue('0')
  expect(await calls(page)).toBe(before)
  await page.mouse.up()
  await expect.poll(() => calls(page)).toBe(before + 1)
  const freq = Number(await page.getByLabel('Frequency (Hz)').inputValue())
  const gain = Number(await page.getByLabel('Gain (dB)').inputValue())
  expect(freq).toBeGreaterThan(1200)
  expect(gain).toBeGreaterThan(2)
  await page.waitForTimeout(400)
  expect(await calls(page)).toBe(before + 1)
})

test('keyboard edits frequency, gain and Q; Delete removes the band', async ({ page }) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  const node = page.getByTestId('eq-node-0')
  await node.focus()
  await expect(node).toHaveAttribute('aria-label', /Band 1, Peaking, 1 kHz, 0\.0 dB, Q 1\.00/)

  await page.keyboard.press('ArrowUp')
  await expect(page.getByLabel('Gain (dB)')).toHaveValue('1')
  await page.keyboard.press('Shift+ArrowUp')
  await expect(page.getByLabel('Gain (dB)')).toHaveValue('1.1')
  await page.keyboard.press('ArrowRight')
  expect(Number(await page.getByLabel('Frequency (Hz)').inputValue())).toBeGreaterThan(1050)
  await page.keyboard.press('Alt+ArrowUp')
  expect(
    Number(await page.getByRole('spinbutton', { name: 'Q', exact: true }).inputValue()),
  ).toBeGreaterThan(1.05)
  await expect(node).toHaveAttribute('aria-valuenow', '1.1')

  await page.keyboard.press('Delete')
  await expect(page.getByTestId('eq-node-0')).toHaveCount(0)
})

test('inspector clamps typed values to the engine limits and says so', async ({ page }) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  const gain = page.getByLabel('Gain (dB)')
  await gain.fill('99')
  await expect(page.getByTestId('eq-inspector')).toContainText('Limit -24 to 24 dB')
  await gain.blur()
  await expect(gain).toHaveValue('24')
  await page.getByRole('spinbutton', { name: 'Q', exact: true }).fill('0')
  await page.getByRole('spinbutton', { name: 'Q', exact: true }).blur()
  await expect(page.getByRole('spinbutton', { name: 'Q', exact: true })).toHaveValue('0.1')
})

test('double-clicking a node resets its gain; adds up to 16 bands', async ({ page }) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  await page.getByLabel('Gain (dB)').fill('6')
  await page.getByLabel('Gain (dB)').press('Enter')
  await expect(page.getByTestId('eq-node-0')).toHaveAttribute('aria-valuenow', '6')
  await page.getByTestId('eq-node-0').dblclick()
  await expect(page.getByLabel('Gain (dB)')).toHaveValue('0')

  const add = page.getByRole('button', { name: 'Add band' })
  for (let index = 1; index < 16; index += 1) await add.click()
  await expect(page.getByTestId('eq-inspector')).toContainText('16 / 16 bands')
  await expect(add).toBeDisabled()
})

test('Graphic and Text modes hold the 10-band EQ and the APO text; Parametric is the default', async ({
  page,
}) => {
  await expect(page.getByRole('button', { name: 'Parametric', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByLabel('Equalizer APO configuration')).toBeHidden()
  await page.getByRole('button', { name: 'Text', exact: true }).click()
  await expect(page.getByLabel('Equalizer APO configuration')).toBeVisible()
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  await expect(page.getByRole('slider', { name: /Hz gain/ })).toHaveCount(10)
  // Preamp stays visible in every mode.
  await expect(page.getByLabel('Preamp dB')).toBeVisible()
})

test('fits 1280x800 without horizontal scroll in both themes and densities', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.getByRole('button', { name: 'Add band' }).click()
  for (const mode of ['light', 'dark']) {
    await page.evaluate((m) => document.documentElement.setAttribute('data-mode', m), mode)
    for (const density of ['comfortable', 'compact']) {
      await page.evaluate((d) => document.documentElement.setAttribute('data-density', d), density)
      await expect(page.getByTestId('eq-node-0')).toBeVisible()
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      )
      expect(overflow).toBeLessThanOrEqual(0)
    }
  }
})
