import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('outputs-choose', async ({ page }) => {
  await openApp(page, 'Outputs')
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const list = page.getByRole('list', { name: 'Audio devices' })
  const row = list.getByRole('listitem').filter({ hasText: 'MacBook Pro Speakers' })
  const use = row.getByRole('button', { name: /^Listen here/ })

  await record(page, 'outputs-choose', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, list, { scale: 1.5, say: 'Find your device' })
    await page.waitForTimeout(700)

    await zoomTo(page, use, { scale: 1.9, say: 'Press Listen here' })
    await clickLike(page, use)
    await expect(
      page.getByRole('status').filter({ hasText: 'Sound now plays on MacBook Pro Speakers' }),
    ).toBeVisible()
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
