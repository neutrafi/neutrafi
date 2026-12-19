import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('apps', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Apps' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Apps' })).toBeVisible()

  const row = page.getByTestId('app-row-com.spotify.client')
  await expect(row).toBeVisible()
  const level = row.getByRole('slider', { name: 'Spotify level' })
  const mute = page.getByRole('button', { name: 'Mute Spotify' })

  await record(page, 'apps', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, row, { scale: 1.6, ms: 600 })
    await glide(page, row.getByRole('meter'))
    await page.waitForTimeout(400)
    await glide(page, level)
    await page.waitForTimeout(400)
    await zoomOut(page, 550)

    await zoomTo(page, mute, { scale: 1.9, ms: 550 })
    await clickLike(page, mute)
    await expect(page.getByRole('button', { name: 'Unmute Spotify' })).toBeVisible()
    await clickLike(page, page.getByRole('button', { name: 'Unmute Spotify' }))
    await zoomOut(page, 550)

    const exclusions = page.getByRole('button', { name: 'Exclusions' })
    await zoomTo(page, exclusions, { scale: 1.9, ms: 550 })
    await clickLike(page, exclusions)
    await expect(page.getByRole('heading', { name: 'Excluded apps' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page, 550)
    await page.waitForTimeout(300)
  })
})
