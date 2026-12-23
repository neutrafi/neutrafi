import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/living-room-rew.txt', import.meta.url))

test('ir-import', async ({ page }) => {
  await openApp(page, 'Calibrate')
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()

  const tile = page.getByTestId('hub-tile-impulse')
  const kind = page.getByRole('group', { name: 'This file is' })
  const save = page.getByRole('button', { name: 'Save correction' })
  const useNow = page.getByRole('button', { name: 'Use now' })
  const exportRow = page.locator('#ir-export-format').locator('xpath=..')

  await record(page, 'ir-import', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, tile, { scale: 1.8, say: 'Press Import… and choose the file' })
    await clickLike(page, tile.getByRole('button', { name: 'Import…' }), { postMs: 120 })
    await expect(page.getByRole('heading', { name: 'Import correction' })).toBeVisible()
    await zoomOut(page)

    await page.getByTestId('ir-file-input').setInputFiles(fixture)
    await expect(page.getByTestId('ir-analysis')).toBeVisible()
    await page.waitForTimeout(300)
    await zoomTo(page, kind, { scale: 1.9, say: 'Say what the file is' })
    await clickLike(page, kind.getByRole('button', { name: 'A room measurement' }))
    await page.waitForTimeout(350)

    await zoomTo(page, save, { scale: 1.9, say: 'Press Save correction, then Use now' })
    await clickLike(page, save)
    await expect(useNow).toBeVisible()
    await page.waitForTimeout(250)
    await clickLike(page, useNow)
    await expect(page.getByRole('button', { name: 'In use' })).toBeVisible()
    await page.waitForTimeout(350)

    await zoomTo(page, exportRow, { scale: 1.9, say: 'Export it for other apps' })
    await page.waitForTimeout(900)
    await zoomOut(page)
    await page.waitForTimeout(250)
  })
})
