import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('apps', async ({ page }) => {
  await openApp(page, 'Apps')
  await expect(page.getByRole('heading', { level: 1, name: 'Apps' })).toBeVisible()

  const row = page.getByTestId('app-row-com.spotify.client')
  await expect(row).toBeVisible()
  const level = row.getByRole('slider', { name: 'Spotify level' })
  const mute = page.getByRole('button', { name: 'Mute Spotify' })

  await record(page, 'apps', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, row, { scale: 1.6, say: 'Each app has its own level' })
    const track = await level.boundingBox()
    if (!track) throw new Error('The level has no bounding box')
    const now = await level.evaluate((node: HTMLInputElement) => node.valueAsNumber / +node.max)
    const middle = track.y + track.height / 2
    await page.mouse.move(track.x + track.width * now, middle)
    await page.waitForTimeout(250)
    await page.mouse.down()
    await page.mouse.move(track.x + track.width * now * 0.5, middle)
    await page.mouse.up()
    await expect(level).not.toHaveValue('55')
    await page.waitForTimeout(700)

    await zoomTo(page, mute, { scale: 1.9, say: 'Press Mute to silence one app' })
    await clickLike(page, mute)
    await expect(page.getByRole('button', { name: 'Unmute Spotify' })).toBeVisible()
    await clickLike(page, page.getByRole('button', { name: 'Unmute Spotify' }))

    const exclusions = page.getByRole('button', { name: 'Exclusions' })
    await zoomTo(page, exclusions, { scale: 1.9, say: 'Open Exclusions' })
    await clickLike(page, exclusions)
    await expect(page.getByRole('heading', { name: 'Excluded apps' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
