import { expect, test } from '@playwright/test'

test('adds and removes a system-wide shortcut in Settings', async ({ page }) => {
  await page.goto('/settings')
  await page.getByRole('button', { name: 'Shortcuts' }).click()
  await expect(page.getByTestId('shortcuts-system')).toBeVisible()
  await expect(page.getByText(/System-wide shortcuts work in every app/)).toBeVisible()

  await page.getByTestId('shortcut-add').click()
  const recorder = page.getByTestId('shortcut-recorder-add')
  await recorder.click()
  await expect(recorder).toContainText('Press keys')
  await page.keyboard.press('Control+Alt+o')

  const row = page.getByTestId('shortcut-row-Ctrl+Alt+O')
  await expect(row).toBeVisible()
  await expect(row).toContainText('Next output')
  await expect(row).toContainText('Ctrl')
  await expect(row).toContainText('Alt')
  await expect(row).toContainText('O')

  await page.reload()
  await page.getByRole('button', { name: 'Shortcuts' }).click()
  await expect(page.getByTestId('shortcut-row-Ctrl+Alt+O')).toBeVisible()

  await page.getByRole('button', { name: 'Remove: Next output' }).click()
  await expect(page.getByTestId('shortcut-row-Ctrl+Alt+O')).toHaveCount(0)
  await page.reload()
  await page.getByRole('button', { name: 'Shortcuts' }).click()
  await expect(page.getByTestId('shortcut-row-Ctrl+Alt+O')).toHaveCount(0)
})
