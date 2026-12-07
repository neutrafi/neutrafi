import { expect, type Page } from '@playwright/test'

/** From the Calibrate hub: the rail button starts the chosen flow directly. */
export async function startMeasurement(page: Page, flow: 'quick' | 'detailed'): Promise<void> {
  if (flow === 'detailed') {
    await page
      .getByRole('button', { name: 'Start detailed measurement' })
      .first()
      .click()
  } else {
    await page
      .getByRole('button', { name: /^Quick (measurement|instead)$/ })
      .first()
      .click()
  }
  await expect(page.getByTestId('room-survey')).toBeVisible()
}

export const startDetailed = (page: Page) => startMeasurement(page, 'detailed')
export const startQuick = (page: Page) => startMeasurement(page, 'quick')
