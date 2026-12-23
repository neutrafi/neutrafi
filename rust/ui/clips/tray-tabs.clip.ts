import { expect, test } from '@playwright/test'
import { clickLike, glide, haveRoom, installCursor, record, zoomOut, zoomTo } from './record'

test('tray-tabs', async ({ page }) => {
  await installCursor(page)
  await haveRoom(page)
  await page.goto('/popover')
  await expect(page.getByRole('group', { name: 'Neutrafi menu-bar popover' })).toBeVisible()
  await expect(page.getByTestId('main-switch')).toBeVisible()
  await page.getByRole('button', { name: 'Start', exact: true }).click()

  const tabs = page.getByRole('tablist', { name: 'Popover sections' })
  const sound = page.getByRole('tab', { name: 'Sound' })
  const apps = page.getByRole('tab', { name: 'Apps' })
  const device = page.getByRole('tab', { name: 'Device' })

  await record(page, 'tray-tabs', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, tabs, { scale: 1.9, say: 'Three tabs: Sound, Apps, Device' })
    await page.waitForTimeout(500)

    await zoomTo(page, page.getByTestId('bypass-button'), {
      scale: 1.8,
      say: 'Sound: volume, switch and bypass',
    })
    await glide(page, page.getByTestId('bypass-button'))
    await page.waitForTimeout(300)
    await zoomOut(page)

    await clickLike(page, apps)
    await expect(apps).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('list', { name: 'App levels' })).toBeVisible()
    await zoomTo(page, page.getByRole('list', { name: 'App levels' }), {
      scale: 1.7,
      say: 'Apps: a level for each app',
    })
    await page.waitForTimeout(300)
    await zoomOut(page)

    await clickLike(page, device)
    await expect(device).toHaveAttribute('aria-selected', 'true')
    const output = page.getByLabel('Output', { exact: true })
    await expect(output).toBeVisible()
    await zoomTo(page, output, { scale: 1.9, say: 'Device: choose the output' })
    await glide(page, output)
    await page.waitForTimeout(300)

    await zoomTo(page, page.getByTestId('format-controls'), {
      scale: 1.9,
      say: 'Set the sample rate and buffer',
    })
    const rate = page.getByRole('combobox', { name: 'Sample rate', exact: true })
    await glide(page, rate)
    await page.waitForTimeout(300)
    await zoomOut(page)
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
