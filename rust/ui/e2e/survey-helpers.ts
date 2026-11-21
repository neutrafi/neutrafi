import { expect, type Page } from '@playwright/test'

/** From the Calibrate hub: New measurement, then pick a mode on the first screen. */
export async function startMeasurement(page: Page, flow: 'quick' | 'detailed'): Promise<void> {
  await page.getByRole('button', { name: 'New measurement' }).click()
  await expect(page.getByTestId('survey-mode-choice')).toBeVisible()
  await page.getByTestId(`survey-mode-${flow}`).click()
  await expect(page.getByTestId('room-survey')).toBeVisible()
}

export const startDetailed = (page: Page) => startMeasurement(page, 'detailed')
export const startQuick = (page: Page) => startMeasurement(page, 'quick')
