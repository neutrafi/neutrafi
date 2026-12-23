import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('eq-undo', async ({ page }) => {
  await openApp(page, 'EQ')
  await page.getByRole('button', { name: 'Add band' }).click()

  const node = page.getByTestId('eq-node-0')
  const gain = page.getByLabel('Gain (dB)')
  const undo = page.getByRole('button', { name: 'Undo', exact: true })
  const redo = page.getByRole('button', { name: 'Redo', exact: true })
  await expect(gain).toHaveValue('0')

  await record(page, 'eq-undo', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, node, { scale: 1.3, say: 'Drag a band' })
    await glide(page, node)
    const box = await node.boundingBox()
    if (!box) throw new Error('EQ band node has no bounding box')
    await page.mouse.down()
    await page.mouse.move(box.x - 60, box.y - 60)
    await page.waitForTimeout(150)
    await page.mouse.up()
    await expect(gain).not.toHaveValue('0')
    await page.waitForTimeout(400)

    await zoomTo(page, undo, { scale: 1.5, say: 'Press Undo to take it back' })
    await clickLike(page, undo)
    await expect(gain).toHaveValue('0')
    await page.waitForTimeout(700)
    await zoomTo(page, redo, { scale: 1.5, say: 'Press Redo to bring it again' })
    await clickLike(page, redo)
    await expect(gain).not.toHaveValue('0')
    await page.waitForTimeout(700)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
