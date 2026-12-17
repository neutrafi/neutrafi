import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/living-room-rew.txt', import.meta.url))

test('ir-import', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()

  const tile = page.getByTestId('hub-tile-impulse')
  const kind = page.getByRole('group', { name: 'This file is' })
  const save = page.getByRole('button', { name: 'Save correction' })
  const useNow = page.getByRole('button', { name: 'Use now' })
  const exportRow = page.locator('#ir-export-format').locator('xpath=..')

  await record(page, 'ir-import', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, tile, { scale: 1.8 })
    await clickLike(page, tile.getByRole('button', { name: 'Import…' }))
    await expect(page.getByRole('heading', { name: 'Import correction' })).toBeVisible()
    await zoomOut(page)

    await page.getByTestId('ir-file-input').setInputFiles(fixture)
    await expect(page.getByTestId('ir-analysis')).toBeVisible()
    await page.waitForTimeout(300)
    await zoomTo(page, kind, { scale: 1.9 })
    await clickLike(page, kind.getByRole('button', { name: 'A room measurement' }))
    await page.waitForTimeout(350)
    await zoomOut(page)

    await zoomTo(page, save, { scale: 1.9 })
    await clickLike(page, save)
    await expect(useNow).toBeVisible()
    await page.waitForTimeout(250)
    await clickLike(page, useNow)
    await expect(page.getByRole('button', { name: 'In use' })).toBeVisible()
    await page.waitForTimeout(350)
    await zoomOut(page)

    await zoomTo(page, exportRow, { scale: 1.9 })
    await page.waitForTimeout(500)
    await zoomOut(page)
    await page.waitForTimeout(250)
  })
})
