import { expect, type Page } from '@playwright/test'

/** From the Calibrate hub: start a new measurement. */
export async function startSurvey(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Calibrate speakers' }).first().click()
  await expect(page.getByTestId('room-survey')).toBeVisible()
}

/** Click the footer primary action and wait for the next step heading. */
export async function continueTo(page: Page, heading: string): Promise<void> {
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: heading, exact: true })).toBeVisible()
}

/** Capture spots with the in-step button until `to` of the 15 planned are measured. */
export async function captureSpots(page: Page, from: number, to: number): Promise<void> {
  for (let done = from + 1; done <= to; done += 1) {
    const capture = page.getByTestId('capture-now')
    await expect(capture).toBeEnabled()
    await capture.click()
    await expect(page.getByText(`${done} of 15 spots`, { exact: true })).toBeVisible()
  }
}
