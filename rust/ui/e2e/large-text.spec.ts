import { expect, test } from '@playwright/test'

// A 1280 × 800 window with everything at 200 %.
test.use({ viewport: { width: 640, height: 400 } })

test('Settings is not wider than the window', async ({ page }) => {
  await page.goto('/settings')
  await expect(page.getByTestId('settings-appearance')).toBeVisible()
  const beside = await page.locator('main').evaluate((main) => main.scrollWidth - main.clientWidth)
  expect(beside).toBe(0)
})
