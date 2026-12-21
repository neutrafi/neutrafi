import AxeBuilder from '@axe-core/playwright'
import { expect, test, type Page } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

test.describe.configure({ timeout: 90_000 })

async function expectNoSeriousViolations(page: Page) {
  const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  const serious = results.violations.filter(
    (violation) => violation.impact === 'serious' || violation.impact === 'critical',
  )
  expect(
    serious.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      nodes: violation.nodes.map((node) => node.target.join(' ')).slice(0, 4),
    })),
  ).toEqual([])
}

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('every survey step has no serious or critical violations', async ({ page }) => {
  await expectNoSeriousViolations(page)
  await startSurvey(page)
  await expect(page.getByRole('heading', { level: 1, name: 'Confirm your setup' })).toBeVisible()
  await expectNoSeriousViolations(page)
  for (const heading of ['Find your speakers', 'Set your levels']) {
    await continueTo(page, heading)
    await expectNoSeriousViolations(page)
  }
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await expectNoSeriousViolations(page)
  await continueTo(page, 'Where do you listen?')
  await expectNoSeriousViolations(page)
  await continueTo(page, 'Measure')
  await captureSpots(page, 0, 5)
  await expectNoSeriousViolations(page)
  await page.getByTestId('stop-here').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await expectNoSeriousViolations(page)
  await continueTo(page, 'Choose your target')
  await expectNoSeriousViolations(page)
  await continueTo(page, 'Correction strength')
  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expectNoSeriousViolations(page)
  await continueTo(page, 'Listen')
  await expectNoSeriousViolations(page)
  await continueTo(page, 'Apply')
  await expectNoSeriousViolations(page)
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await expectNoSeriousViolations(page)
  await continueTo(page, 'All set')
  await expectNoSeriousViolations(page)
})
