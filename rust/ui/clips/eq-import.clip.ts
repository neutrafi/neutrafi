import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/autoeq-parametric.txt', import.meta.url))

test('eq-import', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByTestId('audio-start').click()
  await page.getByRole('tab', { name: 'EQ' }).click()

  const library = page.getByTestId('eq-library')
  const importButton = library.getByRole('button', { name: 'Import…' })
  const sheet = page.getByTestId('eq-import-sheet')
  const confirm = sheet.getByRole('button', { name: 'Import 2 filters' })
  const more = library.getByRole('button', { name: 'More actions for autoeq-parametric' })
  await expect(importButton).toBeVisible()

  await record(page, 'eq-import', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, importButton, { scale: 1.6 })
    await clickLike(page, importButton)
    await expect(sheet).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)
    await page.waitForTimeout(500)

    await page.getByTestId('eq-import-file').setInputFiles(fixture)
    await expect(confirm).toBeVisible()
    await page.waitForTimeout(900)
    await zoomTo(page, confirm, { scale: 1.5 })
    await clickLike(page, confirm)
    await expect(sheet).toHaveCount(0)
    await zoomOut(page)

    await zoomTo(page, more, { scale: 1.6 })
    await clickLike(page, more)
    await expect(
      page.getByRole('menuitem', { name: 'Export as Equalizer APO config' }),
    ).toBeVisible()
    await page.waitForTimeout(1000)
    await page.keyboard.press('Escape')
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
