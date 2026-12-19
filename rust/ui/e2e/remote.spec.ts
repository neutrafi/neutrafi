import { test, expect } from '@playwright/test'

test('Pair a phone turns Remote on from the sheet when it is off', async ({ page }) => {
  await page.goto('/settings')
  await page.getByRole('button', { name: 'Remote devices' }).click()
  await expect(page.getByText('Remote is off')).toBeVisible()
  await page.getByRole('button', { name: 'Pair a phone' }).click()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')
  await page.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByText('Remote is on')).toBeVisible()
})

test('Remote devices is off by default and pairs in the browser mock', async ({ page }) => {
  await page.goto('/settings')
  await page.getByRole('button', { name: 'Remote devices' }).click()

  await expect(page.getByTestId('settings-remote')).toBeVisible()
  await expect(page.getByText('Remote is off')).toBeVisible()

  await page.getByRole('switch', { name: 'Remote' }).click()
  await expect(page.getByText('Remote is on')).toBeVisible()

  // The same pairing sheet the survey opens (F-08).
  await page.getByRole('button', { name: 'Pair a phone' }).click()
  await expect(page.getByTestId('phone-handoff-sheet')).toBeVisible()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')
  await expect(page.getByTestId('phone-handoff-countdown')).toContainText('Expires in')
  await expect(page.getByTestId('phone-handoff-qr').locator('svg')).toBeVisible()
  await page.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByTestId('phone-handoff-sheet')).toHaveCount(0)

  await page.getByRole('button', { name: 'Forget Studio iPhone' }).click()
  await page
    .getByTestId('remote-forget-confirm')
    .getByRole('button', { name: 'Forget phone' })
    .click()
  await expect(page.getByText('No phones paired yet')).toBeVisible()
})
