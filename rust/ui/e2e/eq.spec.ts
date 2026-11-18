import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Sound' }).click()
  await expect(page.getByRole('heading', { name: 'Sound' })).toBeVisible()
  await expect(page.getByTestId('audio-status')).toContainText('Preview')
  await expect(page.locator('canvas[aria-label="EQ frequency response"]')).toBeVisible()
})

test('loads the EQ console with ten graphic bands and flat response', async ({ page }) => {
  await expect(page.getByRole('slider', { name: /Hz gain/ })).toHaveCount(10)
  await expect(page.getByTestId('graphic-value-5')).toHaveText('0.0')
  await expect(page.getByTestId('toast')).toContainText('Preview mode')
})

test('bypass disables the graphic faders and re-enables them', async ({ page }) => {
  const eqOn = page.getByRole('switch', { name: 'EQ on' })
  await eqOn.click()
  await expect(page.getByRole('slider', { name: '1k Hz gain' })).toBeDisabled()
  await eqOn.click()
  await expect(page.getByRole('slider', { name: '1k Hz gain' })).toBeEnabled()
})

test('graphic band, preamp auto and reset round-trip through the backend', async ({ page }) => {
  const fader = page.getByRole('slider', { name: '1k Hz gain' })
  await fader.focus()
  await page.keyboard.press('End')
  for (let index = 0; index < 6; index += 1) await page.keyboard.press('PageDown')
  await expect(page.getByTestId('graphic-value-5')).toHaveText('6.0')
  await page.getByRole('button', { name: 'Auto' }).click()
  await expect(page.getByLabel('Preamp dB')).toHaveValue('-6.0')
  await page.getByRole('button', { name: 'Reset' }).click()
  await expect(page.getByTestId('graphic-value-5')).toHaveText('0.0')
  await expect(page.getByLabel('Preamp dB')).toHaveValue('0.0')
})

test('adds, edits and removes a parametric band', async ({ page }) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  await expect(page.getByLabel('Band 1 type')).toBeVisible()
  await page.getByLabel('Band 1 type').click()
  await page.getByRole('option', { name: 'LS' }).click()
  await page.getByLabel('Band 1 frequency').fill('80')
  await page.getByLabel('Band 1 gain').fill('3')
  await expect(page.getByLabel('Band 1 frequency')).toHaveValue('80')
  await page.getByRole('button', { name: 'Remove band 1' }).click()
  await expect(page.getByLabel('Band 1 type')).toHaveCount(0)
})

test('applies and exports an Equalizer APO configuration', async ({ page }) => {
  const config = `Preamp: -4 dB
GraphicEQ: 31 0; 62 0; 125 0; 250 0; 500 0; 1000 4; 2000 0; 4000 0; 8000 0; 16000 0
Filter: ON PK Fc 1000 Hz Gain 4 dB Q 1.0`
  await page.getByLabel('Equalizer APO configuration').fill(config)
  await page.getByRole('button', { name: 'Apply APO' }).click()
  await expect(page.getByTestId('toast')).toContainText('Equalizer APO config applied')
  await page.getByRole('button', { name: 'Export' }).click()
  await expect(page.getByLabel('Equalizer APO configuration')).toHaveValue(/Preamp: -4.0 dB/)
  await expect(page.getByLabel('Equalizer APO configuration')).toHaveValue(/Filter: ON PK/)
})

test('starts, reapplies and stops the mock system-audio session', async ({ page }) => {
  await page.getByTestId('audio-toggle').click()
  await expect(page.getByTestId('audio-status')).toContainText('Live · 48.0 kHz')
  await expect(page.getByRole('button', { name: 'Apply live' })).toBeVisible()
  await page.getByRole('button', { name: 'Apply live' }).click()
  await expect(page.getByTestId('toast')).toContainText('Live EQ updated')
  await page.getByTestId('audio-toggle').click()
  await expect(page.getByTestId('audio-status')).toContainText('Preview')
})

test('rejects an unsupported APO configuration with a visible error', async ({ page }) => {
  await page.getByLabel('Equalizer APO configuration').fill('Convolution: ir.wav')
  await page.getByRole('button', { name: 'Apply APO' }).click()
  await expect(page.getByTestId('toast')).toContainText('No supported Equalizer APO commands found')
})

test('the target sub-view computes presets and fine-tune values client-side', async ({ page }) => {
  await page.getByRole('button', { name: 'Target' }).click()
  await expect(page.getByRole('heading', { name: 'Preference' })).toBeVisible()
  await expect(page.getByRole('button', { name: /Preference/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  )

  await page.getByRole('button', { name: /Bass-forward/ }).click()
  await expect(page.getByRole('button', { name: /Bass-forward/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByText('+9.0 dB')).toBeVisible()

  const bass = page.getByRole('slider', { name: 'Bass' })
  await bass.focus()
  await page.keyboard.press('Home')
  await expect(page.getByText('+0.0 dB').first()).toBeVisible()
})
