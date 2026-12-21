import { expect, test } from '@playwright/test'

test('a number field steps at once and keeps typed text until Enter', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  const field = page.getByRole('spinbutton', { name: 'Preamp dB' })
  const slider = page.getByRole('slider', { name: /preamp/i })
  await field.fill('-6')
  await field.press('Enter')
  await expect(slider).toHaveAttribute('aria-valuenow', '-6')

  // The browser sends a step without an input type, so it applies at once.
  await field.press('ArrowUp')
  await expect(slider).toHaveAttribute('aria-valuenow', '-5.9')

  await field.press('ControlOrMeta+a')
  await field.pressSequentially('-12')
  await expect(slider).toHaveAttribute('aria-valuenow', '-5.9')
  await field.press('Tab')
  await expect(slider).toHaveAttribute('aria-valuenow', '-12')
})
