import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('eq-undo', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByTestId('audio-start').click()
  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: 'Add band' }).click()

  const node = page.getByTestId('eq-node-0')
  const gain = page.getByLabel('Gain (dB)')
  const undo = page.getByRole('button', { name: 'Undo', exact: true })
  const redo = page.getByRole('button', { name: 'Redo', exact: true })
  await expect(gain).toHaveValue('0')

  await record(page, 'eq-undo', async () => {
    await page.waitForTimeout(400)
    await glide(page, node)
    const box = await node.boundingBox()
    if (!box) throw new Error('EQ band node has no bounding box')
    await page.mouse.down()
    await page.mouse.move(box.x - 60, box.y - 60, { steps: 20 })
    await page.waitForTimeout(150)
    await page.mouse.up()
    await expect(gain).not.toHaveValue('0')
    await page.waitForTimeout(400)

    await zoomTo(page, undo, { scale: 1.5 })
    await clickLike(page, undo)
    await expect(gain).toHaveValue('0')
    await page.waitForTimeout(700)
    await clickLike(page, redo)
    await expect(gain).not.toHaveValue('0')
    await page.waitForTimeout(700)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
