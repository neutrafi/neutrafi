import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('outputs-path', async ({ page }) => {
  await openApp(page, 'Outputs')
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const card = page.getByTestId('signal-path-card')
  const steps = card.getByRole('list', { name: 'Signal path' })
  const bitPerfect = page.getByTestId('bit-perfect-switch')

  await record(page, 'outputs-path', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, steps, { scale: 1.6, say: 'Follow the sound from the app to the device' })
    await page.waitForTimeout(1100)

    await zoomTo(page, bitPerfect, {
      scale: 1.9,
      say: 'Switch on Bit-perfect when Neutrafi is off',
    })
    await expect(bitPerfect).toBeEnabled()
    await clickLike(page, bitPerfect)
    await expect(bitPerfect).toBeChecked()
    await page.waitForTimeout(300)
    await clickLike(page, bitPerfect)
    await expect(bitPerfect).not.toBeChecked()
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
