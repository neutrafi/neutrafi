import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('eq-graphic', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByRole('heading', { name: 'EQ', exact: true })).toBeVisible()
  await expect(page.locator('canvas[aria-label="EQ frequency response"]')).toBeVisible()

  const fader = page.getByRole('slider', { name: '1k Hz gain' })
  const value = page.getByTestId('graphic-value-5')
  const preamp = page.getByLabel('Preamp dB')

  await record(page, 'eq-graphic', async () => {
    await page.waitForTimeout(600)
    await clickLike(page, page.getByRole('button', { name: 'Graphic', exact: true }))
    await expect(page.getByRole('slider', { name: /Hz gain/ })).toHaveCount(10)
    await expect(value).toHaveText('0.0')
    await page.waitForTimeout(600)

    await zoomTo(page, fader, { scale: 1.85 })
    await glide(page, fader)
    const box = await fader.boundingBox()
    if (!box) throw new Error('1k Hz fader has no bounding box')
    const cx = box.x + box.width / 2
    const cy = box.y + box.height / 2
    await page.mouse.down()
    await page.waitForTimeout(100)
    await page.mouse.move(cx, cy - 65, { steps: 18 })
    await page.waitForTimeout(200)
    await page.mouse.up()
    await page.waitForTimeout(600)
    await expect(value).not.toHaveText('0.0')
    expect(Number(await value.textContent())).toBeGreaterThan(2)
    await zoomOut(page)

    await zoomTo(page, preamp, { scale: 1.85 })
    await clickLike(page, page.getByRole('button', { name: 'Auto' }))
    await expect(preamp).not.toHaveValue('0.0')
    await page.waitForTimeout(600)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
