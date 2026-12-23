import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('calibrate-measure', async ({ page }) => {
  await openApp(page, 'Calibrate')
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Calibrate speakers' }).first().click()
  await expect(page.getByTestId('room-survey')).toBeVisible()
  await expect(page.getByRole('heading', { level: 1, name: 'Confirm your setup' })).toBeVisible()
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Find your speakers' })).toBeVisible()
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Set your levels' })).toBeVisible()
  await page.getByTestId('level-next').scrollIntoViewIfNeeded()

  const primary = page.getByTestId('survey-primary')
  const levelNext = page.getByTestId('level-next')

  await record(page, 'calibrate-measure', async () => {
    await page.waitForTimeout(50)
    await zoomTo(page, levelNext.locator('xpath=ancestor::*[contains(@class, "nf-card")][1]'), {
      scale: 1.8,
      say: 'Set your levels',
    })
    await clickLike(page, levelNext)
    await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
    await page.waitForTimeout(100)

    await zoomTo(page, primary, { scale: 1.1 })
    await clickLike(page, primary, { postMs: 150 })
    await expect(
      page.getByRole('heading', { level: 1, name: 'Where do you listen?' }),
    ).toBeVisible()

    await zoomTo(page, page.getByRole('group', { name: 'Listening area' }), {
      scale: 1.2,
      say: 'Choose where you listen',
    })
    await clickLike(page, page.getByTestId('survey-area-seat'))
    await zoomTo(page, primary, { scale: 1.1 })
    await clickLike(page, primary, { postMs: 150 })
    await expect(page.getByRole('heading', { level: 1, name: 'Measure' })).toBeVisible()

    await zoomTo(page, page.getByTestId('capture-now'), {
      scale: 1.8,
      say: 'Press Capture at each spot',
    })
    for (let done = 1; done <= 2; done += 1) {
      const capture = page.getByTestId('capture-now')
      await expect(capture).toBeEnabled()
      await clickLike(page, capture)
      await expect(page.getByText(`${done} of 15 spots`, { exact: true })).toBeVisible()
    }
    await expect(page.getByTestId('spots-measured')).toHaveText('2')
    await page.waitForTimeout(100)
    await zoomOut(page)
    await page.waitForTimeout(150)
  })
})
