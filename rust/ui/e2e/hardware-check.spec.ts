import { test, expect } from '@playwright/test'

test('Hardware check runs its quiet checks and exports a local report in the browser mock', async ({
  page,
}) => {
  await page.goto('/settings')
  await page.getByRole('button', { name: 'Diagnostics' }).click()

  await expect(page.getByRole('heading', { name: 'Hardware check' })).toBeVisible()
  await expect(page.getByTestId('dropouts-underruns')).toHaveText('0')

  const devices = page.getByTestId('check-devices')
  await devices.getByRole('button', { name: 'Run' }).click()
  await expect(devices.getByTestId('check-status')).toHaveText('Pass')
  await expect(devices.getByText('Desk speakers', { exact: true })).toBeVisible()

  const sweep = page.getByTestId('check-sweep')
  await page.getByRole('button', { name: 'Play left' }).click()
  await page.getByRole('button', { name: 'I heard it on left' }).click()
  await page.getByRole('button', { name: 'I heard it on right' }).click()
  await page.getByRole('button', { name: 'I heard it on both' }).click()
  await expect(sweep.getByTestId('check-status')).toHaveText('Pass')

  const slider = page.getByRole('slider', { name: 'Check level' })
  await expect(slider).toHaveAttribute('max', '-12')

  await page.getByTestId('check-survey').getByRole('button', { name: 'Run' }).click()
  await expect(page.getByTestId('check-survey').getByTestId('check-status')).toHaveText('Pass')

  await page.getByRole('button', { name: 'Export report' }).click()
  await expect(page.getByTestId('report-exported')).toContainText('Neutrafi-report-')
})
