import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('phone-allow', async ({ page }) => {
  await openApp(page, 'Settings')
  await page.getByRole('button', { name: 'Remote devices' }).click()
  await page.getByRole('button', { name: 'Pair a phone' }).click()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')

  const question = page.getByRole('dialog', { name: 'Allow this phone?' })

  await record(page, 'phone-allow', async () => {
    await zoomTo(page, page.getByTestId('phone-handoff-code'), {
      scale: 1.8,
      say: 'Type the code on the phone',
    })
    await page.waitForTimeout(900)
    await zoomOut(page)
    // The phone sent the code: the preview has no phone, so the clip says it did.
    await page.evaluate(async (mock) => {
      const { simulateRemotePhoneCode } = (await import(mock)) as typeof import('../src/lib/mock')
      simulateRemotePhoneCode()
    }, '/src/lib/mock/index.ts')
    await expect(question).toBeVisible()
    await page.waitForTimeout(400)

    await zoomTo(page, page.getByTestId('pairing-question-number'), {
      scale: 1.8,
      say: 'Compare it with the number on the phone',
    })
    await page.waitForTimeout(1200)
    const allow = question.getByRole('button', { name: 'Allow', exact: true })
    await zoomTo(page, allow, { scale: 1.8, say: 'The same number? Press Allow' })
    await clickLike(page, allow)
    await expect(question).toHaveCount(0)
    await expect(page.getByTestId('phone-handoff-connection')).toHaveText('Phone connected')
    await zoomOut(page)
    await page.waitForTimeout(700)
  })
})
