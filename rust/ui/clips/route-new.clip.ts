import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, typeLike, zoomOut, zoomTo } from './record'

test('route-new', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByTestId('audio-start').click()
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await page.getByRole('button', { name: 'Routes & Compare' }).click()
  const newRoute = page.getByRole('button', { name: 'New route' })
  await expect(newRoute).toBeVisible()

  const editor = page.getByRole('dialog', { name: 'New route' })
  const rows = page.getByRole('list', { name: 'Output routes' }).getByRole('listitem')
  const row = rows.filter({ hasText: 'Desk monitors' })

  await record(page, 'route-new', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, newRoute, { scale: 1.8 })
    await clickLike(page, newRoute)
    await expect(editor).toBeVisible()
    await zoomOut(page, 550)

    const name = editor.getByLabel('Name')
    const left = editor.getByLabel('Channels L')
    const right = editor.getByLabel('R', { exact: true })
    await zoomTo(page, name, { scale: 1.8 })
    await typeLike(name, 'Desk monitors')
    await page.waitForTimeout(400)
    // The native lists open outside the page, so the clip shows only the choice.
    await zoomTo(page, right, { scale: 1.8 })
    await glide(page, left)
    await left.selectOption('7')
    await page.waitForTimeout(500)
    await glide(page, right)
    await right.selectOption('8')
    await page.waitForTimeout(700)
    await zoomOut(page, 550)
    await clickLike(page, editor.getByRole('button', { name: 'Save' }))
    await expect(editor).toHaveCount(0)
    await zoomOut(page, 550)

    const use = row.getByRole('button', { name: 'Use' })
    await zoomTo(page, use, { scale: 1.8 })
    await clickLike(page, use)
    await expect(row).toContainText('In use')
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
