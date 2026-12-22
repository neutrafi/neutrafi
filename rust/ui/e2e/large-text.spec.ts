import { expect, test } from '@playwright/test'
import { startSurvey } from './survey-helpers'

// A 1280 × 800 window with everything at 200 %.
test.use({ viewport: { width: 640, height: 400 } })

test('Settings is not wider than the window', async ({ page }) => {
  await page.goto('/settings')
  await expect(page.getByTestId('settings-appearance')).toBeVisible()
  const beside = await page.locator('main').evaluate((main) => main.scrollWidth - main.clientWidth)
  expect(beside).toBe(0)
})

test('the gear brings the Settings tab into view', async ({ page }) => {
  await page.goto('/')
  const tab = page.getByRole('tab', { name: 'Settings', exact: true })
  await expect(tab).not.toBeInViewport()
  await page.getByTestId('settings-gear').click()
  // The tab list scrolls by whole pixels, so 1 px of the 73 px tab may stay out of view.
  await expect(tab).toBeInViewport({ ratio: 72 / 73 })
})

test('the names of the survey steps do not cover each other', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await startSurvey(page)
  const steps = page.getByTestId('survey-step-rail').getByRole('button')
  const boxes = await steps.evaluateAll((all) =>
    all.map((step) => step.getBoundingClientRect()).map(({ left, right }) => ({ left, right })),
  )
  expect(boxes).toHaveLength(10)
  for (let i = 1; i < boxes.length; i += 1) {
    expect(boxes[i].left).toBeGreaterThanOrEqual(boxes[i - 1].right)
  }
})
