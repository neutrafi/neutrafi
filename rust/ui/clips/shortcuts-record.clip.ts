import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('shortcuts-record', async ({ page }) => {
  await installCursor(page)
  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  const nav = page.getByRole('button', { name: 'Shortcuts' })
  const system = page.getByTestId('shortcuts-system')
  const add = page.getByTestId('shortcut-add')
  const recorder = page.getByTestId('shortcut-recorder-add')
  const row = page.getByTestId('shortcut-row-Ctrl+Alt+O')

  await record(page, 'shortcuts-record', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, nav, { scale: 1.9 })
    await clickLike(page, nav)
    await expect(system).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    await zoomTo(page, system, { scale: 1.55 })
    await clickLike(page, add)
    await expect(page.getByTestId('shortcut-add-row')).toBeVisible()
    await page.waitForTimeout(250)

    await zoomTo(page, recorder, { scale: 1.9 })
    await clickLike(page, recorder)
    await expect(recorder).toContainText('Press keys')
    await page.waitForTimeout(300)
    await page.keyboard.press('Control+Alt+o')
    await expect(row).toBeVisible()
    await expect(row).toContainText('Next output')
    await page.waitForTimeout(900)
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
