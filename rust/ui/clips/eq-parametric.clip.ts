import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('eq-parametric', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByTestId('eq-graph')).toBeVisible()
  await expect(page.getByTestId('eq-inspector')).toContainText('No bands yet')

  const node = page.getByTestId('eq-node-0')
  const bandCard = page.getByTestId('band-card-0')
  const gain = page.getByLabel('Gain (dB)')
  const frequency = page.getByLabel('Frequency (Hz)')

  await record(page, 'eq-parametric', async () => {
    await page.waitForTimeout(600)
    const addBand = page.getByRole('button', { name: 'Add band' })
    await zoomTo(page, addBand, { scale: 1.8 })
    await clickLike(page, addBand)
    await expect(node).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Band 1' })).toBeVisible()
    await page.waitForTimeout(400)

    await clickLike(page, bandCard)
    await expect(bandCard).toHaveAttribute('aria-pressed', 'true')
    await page.waitForTimeout(400)
    await zoomOut(page)

    await zoomTo(page, node, { scale: 1.9 })
    await glide(page, node)
    const box = await node.boundingBox()
    if (!box) throw new Error('EQ band node has no bounding box')
    const cx = box.x + box.width / 2
    const cy = box.y + box.height / 2
    await page.mouse.down()
    await page.waitForTimeout(100)
    await page.mouse.move(cx + 114, cy - 76, { steps: 12 })
    await page.waitForTimeout(150)
    await page.mouse.move(cx + 228, cy - 133, { steps: 12 })
    await page.waitForTimeout(200)
    await page.mouse.up()
    await page.waitForTimeout(600)

    expect(Number(await frequency.inputValue())).toBeGreaterThan(1200)
    expect(Number(await gain.inputValue())).toBeGreaterThan(2)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
