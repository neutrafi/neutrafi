import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('target-library', async ({ page }) => {
  await openApp(page, 'EQ')
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  const section = page.getByTestId('room-target-section')
  await expect(section).toBeVisible()
  await expect(section.getByRole('button', { name: /Studio flat/ })).toBeVisible()

  const studioFlat = section.getByRole('button', { name: /Studio flat/ })
  const bar = page.getByTestId('room-target-bar')
  const compare = page.getByRole('combobox', { name: 'Compare with' })
  const legend = page.getByTestId('target-legend')
  const bass = page.getByRole('slider', { name: 'Bass' })

  await record(page, 'target-library', async () => {
    await page.waitForTimeout(300)
    await zoomTo(page, studioFlat, { scale: 1.8, say: 'Choose a Target' })
    await clickLike(page, studioFlat)
    await expect(studioFlat).toHaveAttribute('aria-pressed', 'true')
    await expect(bar).toContainText('Previewing · not applied')
    await page.waitForTimeout(200)

    await zoomTo(page, compare, { scale: 1.8, say: 'Compare it with another one' })
    await clickLike(page, compare)
    await page.waitForTimeout(250)
    await clickLike(page, page.getByRole('option', { name: 'Living-room warm' }))
    await expect(legend).toContainText('Living-room warm')
    await page.waitForTimeout(150)

    await zoomTo(page, page.getByRole('region', { name: 'Fine-tune' }), {
      scale: 1.8,
      say: 'Fine-tune Bass and Treble',
    })
    await glide(page, bass)
    const box = await bass.boundingBox()
    if (!box) throw new Error('Bass slider has no bounding box')
    const cx = box.x + box.width / 2
    const cy = box.y + box.height / 2
    await page.mouse.down()
    await page.waitForTimeout(100)
    await page.mouse.move(cx + 90, cy)
    await page.waitForTimeout(150)
    await page.mouse.up()
    await page.waitForTimeout(600)

    await expect(page.getByTestId('target-graph-title')).toHaveText('Your target')
    await expect(legend).toContainText('Living-room warm')
    expect(Number(await bass.getAttribute('aria-valuenow'))).not.toBe(0)
    await page.waitForTimeout(200)
    await zoomOut(page)
    await page.waitForTimeout(100)
  })
})
