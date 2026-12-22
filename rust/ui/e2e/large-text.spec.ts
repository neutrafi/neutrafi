import { expect, test } from '@playwright/test'

// A 1280 × 800 window with everything at 200 %.
test.use({ viewport: { width: 640, height: 400 } })

test('Settings is not wider than the window', async ({ page }) => {
  await page.goto('/settings')
  await expect(page.getByTestId('settings-appearance')).toBeVisible()
  const beside = await page.locator('main').evaluate((main) => main.scrollWidth - main.clientWidth)
  expect(beside).toBe(0)
})

test('the gear brings the Settings tab into view', async ({ page }) => {
  await page.goto('/')
  const tab = page.getByRole('tab', { name: 'Settings', exact: true })
  await expect(tab).not.toBeInViewport()
  await page.getByTestId('settings-gear').click()
  await expect(tab).toBeInViewport({ ratio: 1 })
})
