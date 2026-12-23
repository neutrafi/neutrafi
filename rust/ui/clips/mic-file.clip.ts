import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/measurement-mic.txt', import.meta.url))

test('mic-file', async ({ page }) => {
  await openApp(page, 'Calibrate')
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()

  const add = page.getByRole('button', { name: 'Add calibration file' })
  const choose = page.getByRole('button', { name: 'Import file' })
  const save = page.getByRole('button', { name: 'Save microphone' })

  await record(page, 'mic-file', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, add, { scale: 1.8, say: 'Press Add calibration file' })
    await clickLike(page, add, { postMs: 120 })
    await expect(page.getByRole('heading', { name: 'Microphones' })).toBeVisible()
    await zoomOut(page)

    // The system's file dialog cannot be recorded, so the file is set directly.
    await zoomTo(page, choose, { scale: 1.8, say: 'Press Import file' })
    await page.getByTestId('mic-file-input').setInputFiles(fixture)
    await expect(save).toBeVisible()
    await zoomOut(page)

    await zoomTo(page, save.locator('xpath=ancestor::*[contains(@class, "nf-card")][1]'), {
      scale: 1.6,
      say: 'Check it and press Save microphone',
    })
    await clickLike(page, save)
    const saved = page.getByRole('listitem').filter({ hasText: 'Measurement mic' })
    await expect(saved).toBeVisible()
    await zoomOut(page)
    await zoomTo(page, saved, { scale: 1.4, say: 'The microphone is ready to use' })
    await page.waitForTimeout(700)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
