import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('outputs-choose', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const list = page.getByRole('list', { name: 'Audio devices' })
  const row = list.getByRole('listitem').filter({ hasText: 'MacBook Pro Speakers' })
  const use = row.getByRole('button', { name: 'Use this output' })

  await record(page, 'outputs-choose', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, list, { scale: 1.5 })
    await page.waitForTimeout(400)
    await zoomOut(page, 550)

    await zoomTo(page, use, { scale: 1.9 })
    await clickLike(page, use)
    await expect(
      page.getByRole('status').filter({ hasText: 'Default output is now MacBook Pro Speakers.' }),
    ).toBeVisible()
    await zoomOut(page, 550)
    await page.waitForTimeout(300)
  })
})
