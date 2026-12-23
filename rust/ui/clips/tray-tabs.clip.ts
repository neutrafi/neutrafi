import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('tray-tabs', async ({ page }) => {
  await installCursor(page)
  await page.goto('/popover')
  await expect(page.getByRole('group', { name: 'Neutrafi menu-bar popover' })).toBeVisible()
  await expect(page.getByTestId('main-switch')).toBeVisible()

  const tabs = page.getByRole('tablist', { name: 'Popover sections' })
  const sound = page.getByRole('tab', { name: 'Sound' })
  const apps = page.getByRole('tab', { name: 'Apps' })
  const device = page.getByRole('tab', { name: 'Device' })

  await record(page, 'tray-tabs', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, tabs, { scale: 1.9 })
    await page.waitForTimeout(300)
    await zoomOut(page, 550)

    await zoomTo(page, page.getByTestId('bypass-button'), { scale: 1.8 })
    await glide(page, page.getByTestId('bypass-button'))
    await page.waitForTimeout(300)
    await zoomOut(page, 550)

    await clickLike(page, apps)
    await expect(apps).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('list', { name: 'App levels' })).toBeVisible()
    await zoomTo(page, page.getByRole('list', { name: 'App levels' }), { scale: 1.7 })
    await page.waitForTimeout(300)
    await zoomOut(page, 550)

    await clickLike(page, device)
    await expect(device).toHaveAttribute('aria-selected', 'true')
    const output = page.getByLabel('Output', { exact: true })
    await expect(output).toBeVisible()
    await zoomTo(page, output, { scale: 1.9 })
    await glide(page, output)
    await page.waitForTimeout(300)
    await zoomOut(page, 550)

    await zoomTo(page, page.getByTestId('format-controls'), { scale: 1.9 })
    const rate = page.getByRole('combobox', { name: 'Sample rate', exact: true })
    await glide(page, rate)
    await page.waitForTimeout(300)
    await zoomOut(page, 550)
    await rate.selectOption('96000')
    const dialog = page.getByTestId('sample-rate-dialog')
    await expect(dialog).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, dialog.getByRole('button', { name: 'Change' }))
    await expect(rate).toHaveValue('96000')
    await page.waitForTimeout(500)

    await clickLike(page, sound)
    await expect(sound).toHaveAttribute('aria-selected', 'true')
    await page.waitForTimeout(300)
  })
})
