import AxeBuilder from '@axe-core/playwright'
import { expect, test } from '@playwright/test'

test('has no serious or critical automated accessibility violations on Home and Settings', async ({
  page,
}) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()

  const home = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  const homeSerious = home.violations.filter(
    (violation) => violation.impact === 'serious' || violation.impact === 'critical',
  )
  expect(
    homeSerious.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      nodes: violation.nodes.map((node) => node.target.join(' ')).slice(0, 4),
    })),
  ).toEqual([])

  await page.getByRole('tab', { name: 'Settings' }).click()
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  await expectNoSeriousViolations(page)

  await page.getByRole('button', { name: 'Dark', exact: true }).click()
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'dark')
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByRole('tab', { name: 'Settings' }).click()
  await expectNoSeriousViolations(page)

  await page.goto('/popover')
  await expect(page.getByTestId('dense-popover')).toBeVisible()
  await expectNoSeriousViolations(page)
})

async function expectNoSeriousViolations(page: import('@playwright/test').Page) {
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
