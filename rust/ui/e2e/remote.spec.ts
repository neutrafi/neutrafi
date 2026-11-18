import { test, expect } from '@playwright/test'

test('Remote devices is off by default and pairs in the browser mock', async ({ page }) => {
  await page.goto('/settings')
  await page.getByRole('button', { name: 'Remote devices' }).click()

  await expect(page.getByTestId('settings-remote')).toBeVisible()
  await expect(page.getByText('Remote is off')).toBeVisible()

  await page.getByRole('switch', { name: 'Enable Remote' }).click()
  await expect(page.getByText('Remote is on')).toBeVisible()

  await page.getByRole('button', { name: 'Pair a phone' }).click()
  await expect(page.getByTestId('remote-pairing-code')).toContainText('428')
  await expect(page.getByTestId('remote-pairing-countdown')).toContainText('Expires in')
  await expect(page.getByTestId('remote-qr').locator('svg')).toBeVisible()

  await page.getByRole('button', { name: 'Forget Studio iPhone' }).click()
  await expect(page.getByText('No phones paired yet')).toBeVisible()
})
