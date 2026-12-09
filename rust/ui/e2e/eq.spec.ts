import { expect, test, type Page } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByRole('heading', { name: 'EQ', exact: true })).toBeVisible()
  await expect(page.locator('canvas[aria-label="EQ frequency response"]')).toBeVisible()
})

/** Room profiles get the room target library; the legacy target view stays on other profiles. */
async function useFlatProfile(page: Page): Promise<void> {
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /Flat/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Flat')
}

test('loads the EQ console with ten graphic bands and flat response', async ({ page }) => {
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  await expect(page.getByRole('slider', { name: /Hz gain/ })).toHaveCount(10)
  await expect(page.getByTestId('graphic-value-5')).toHaveText('0.0')
  await expect(page.getByTestId('toast')).toContainText('Preview mode')
})

test('Sound has no second on/off, Start or Preview controls (one Correction model)', async ({
  page,
}) => {
  await expect(page.getByRole('switch', { name: 'EQ on' })).toHaveCount(0)
  await expect(page.getByText('Processing')).toHaveCount(0)
  await expect(page.getByRole('button', { name: /system audio/i })).toHaveCount(0)
  await expect(page.getByTestId('audio-toggle')).toHaveCount(0)
  await expect(page.getByTestId('audio-status')).toHaveCount(0)
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  await expect(page.getByRole('slider', { name: '1k Hz gain' })).toBeEnabled()
  await expect(page.getByTestId('status-badge')).toContainText('Correction on')
})

test('graphic band, preamp auto and reset round-trip through the backend', async ({ page }) => {
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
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

test('applies and exports an Equalizer APO configuration', async ({ page }) => {
  const config = `Preamp: -4 dB
GraphicEQ: 31 0; 62 0; 125 0; 250 0; 500 0; 1000 4; 2000 0; 4000 0; 8000 0; 16000 0
Filter: ON PK Fc 1000 Hz Gain 4 dB Q 1.0`
  await page.getByRole('button', { name: 'Text', exact: true }).click()
  await page.getByLabel('Equalizer APO configuration').fill(config)
  await page.getByRole('button', { name: 'Apply APO' }).click()
  await expect(page.getByTestId('toast')).toContainText('Equalizer APO config applied')
  // The APO panel's own Export, not the editor's Export menu.
  await page.getByRole('button', { name: 'Export', exact: true }).click()
  await expect(page.getByLabel('Equalizer APO configuration')).toHaveValue(/Preamp: -4.0 dB/)
  await expect(page.getByLabel('Equalizer APO configuration')).toHaveValue(/Filter: ON PK/)
})

test('the Home Correction switch starts the system-audio path; Sound re-applies it live', async ({
  page,
}) => {
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByText('Audio idle').or(page.getByText('System audio idle'))).toBeVisible()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)

  await page.getByRole('tab', { name: 'EQ' }).click()
  const applyLive = page.getByRole('button', { name: 'Apply live' })
  await expect(applyLive).toBeVisible()
  await applyLive.click()
  await expect(applyLive).toBeEnabled()
})

test('rejects an unsupported APO configuration with a visible error', async ({ page }) => {
  await page.getByRole('button', { name: 'Text', exact: true }).click()
  await page.getByLabel('Equalizer APO configuration').fill('Convolution: ir.wav')
  await page.getByRole('button', { name: 'Apply APO' }).click()
  await expect(page.getByTestId('toast')).toContainText('No supported Equalizer APO commands found')
})

test('the target sub-view computes presets and fine-tune values client-side', async ({ page }) => {
  await useFlatProfile(page)
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Flat' })).toBeVisible()
  await expect(page.getByRole('button', { name: /^Flat No shelf/ })).toHaveAttribute(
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

test('Target shows Auditioning vs Saved and keeps a sticky save bar in view', async ({ page }) => {
  await useFlatProfile(page)
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await expect(page.getByTestId('target-state-chip')).toHaveText('Saved')
  await page.getByRole('button', { name: /Bass-forward/ }).click()
  await expect(page.getByTestId('target-state-chip')).toHaveText('Auditioning')
  await page.setViewportSize({ width: 1280, height: 600 })
  const bar = page.getByTestId('target-save-bar')
  await expect(bar).toBeInViewport({ ratio: 1 })
  await expect(bar.getByRole('button', { name: 'Save to profile' })).toBeEnabled()
  await page.getByRole('slider', { name: 'Treble' }).focus()
  await page.keyboard.press('End')
  await expect(bar).toBeInViewport({ ratio: 1 })
})

test('Settings > General stops system audio once it is running', async ({ page }) => {
  await page.getByRole('tab', { name: 'Home' }).click()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByTestId('settings-gear').click()
  await page.getByRole('button', { name: 'General' }).click()
  const stop = page.getByTestId('stop-system-audio')
  await expect(stop).toBeEnabled()
  await stop.click()
  await expect(stop).toBeDisabled()
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByTestId('audio-start')).toBeVisible()
})
