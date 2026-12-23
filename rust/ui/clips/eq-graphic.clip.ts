import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('eq-graphic', async ({ page }) => {
  await openApp(page, 'EQ')
  await expect(page.locator('canvas[aria-label="EQ frequency response"]')).toBeVisible()

  const graphic = page.getByRole('button', { name: 'Graphic', exact: true })
  const fader = page.getByRole('slider', { name: '1k Hz gain' })
  const value = page.getByTestId('graphic-value-5')
  const preamp = page.getByLabel('Preamp dB')
  const auto = page.getByRole('button', { name: 'Auto' })

  await record(page, 'eq-graphic', async () => {
    await page.waitForTimeout(600)
    await zoomTo(page, graphic, { scale: 1.85, say: 'Choose Graphic' })
    await clickLike(page, graphic)
    await expect(page.getByRole('slider', { name: /Hz gain/ })).toHaveCount(10)
    await expect(value).toHaveText('0.0')

    await zoomTo(page, fader, { scale: 1.85, say: 'Drag a fader up or down' })
    await glide(page, fader)
    const box = await fader.boundingBox()
    if (!box) throw new Error('1k Hz fader has no bounding box')
    const cx = box.x + box.width / 2
    const cy = box.y + box.height / 2
    await page.mouse.down()
    await page.waitForTimeout(100)
    await page.mouse.move(cx, cy - 65)
    await page.waitForTimeout(200)
    await page.mouse.up()
    await page.waitForTimeout(600)
    expect(Number(await value.textContent())).toBeGreaterThan(2)

    await zoomTo(page, auto, { scale: 1.85, say: 'Press Auto to keep boosts from clipping' })
    await clickLike(page, auto)
    await expect(preamp).not.toHaveValue('0.0')
    await page.waitForTimeout(900)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
