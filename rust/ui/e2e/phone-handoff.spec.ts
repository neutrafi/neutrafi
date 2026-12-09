import { expect, test } from '@playwright/test'

test('phone hand-off shows pairing, connection and per-position capture status', async ({
  page,
}) => {
  await page.goto('/calibrate/survey?mode=new')
  await expect(page.getByTestId('room-survey')).toBeVisible()
  // Setup → Speakers → Levels → Area.
  for (let step = 0; step < 3; step += 1) {
    await page.getByTestId('survey-primary').click()
  }
  await expect(page.getByRole('heading', { level: 1, name: 'Where do you listen?' })).toBeVisible()
  await page.getByRole('button', { name: 'Continue on phone' }).last().click()

  const sheet = page.getByTestId('phone-handoff-sheet')
  await expect(sheet).toBeVisible()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')
  await expect(page.getByTestId('phone-handoff-countdown')).toContainText('Expires in')
  await expect(page.getByTestId('phone-position-1')).toContainText('Current')
  await expect(page.getByTestId('phone-handoff-count')).toContainText('0 / 15 captured')

  await sheet.getByRole('button', { name: 'Simulate pairing' }).click()
  await expect(page.getByTestId('phone-handoff-connection')).toHaveText('Pixel 8 connected')

  await sheet.getByRole('button', { name: 'Simulate capture' }).click()
  await expect(page.getByTestId('phone-handoff-count')).toContainText('1 / 15 captured')
  await expect(page.getByTestId('phone-position-1')).toContainText('Captured')
  await expect(page.getByTestId('phone-position-2')).toContainText('Current')

  await sheet.getByRole('button', { name: 'Continue on desktop' }).click()
  await expect(sheet).toHaveCount(0)
})
