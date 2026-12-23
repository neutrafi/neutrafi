import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('first-launch', async ({ page }) => {
  await installCursor(page)
  // The wizard opens by itself only in the desktop app; ?onboarding=1 opens it in the browser preview.
  await page.goto('/?onboarding=1')
  const wizard = page.getByTestId('onboarding-wizard')
  await expect(wizard).toBeVisible()
  await expect(wizard.getByRole('heading', { name: 'Choose where sound goes' })).toBeVisible()

  await record(page, 'first-launch', async () => {
    await page.waitForTimeout(400)
    const output = wizard.getByRole('radio').first()
    await zoomTo(page, output, { scale: 1.6, say: 'Choose your output' })
    await clickLike(page, output)
    await zoomOut(page)

    await clickLike(page, page.getByTestId('wizard-next'))
    await expect(page.getByTestId('wizard-step-permissions')).toBeVisible()
    await zoomTo(page, page.getByTestId('wizard-step-permissions'), {
      scale: 1.5,
      say: 'Check the permissions',
    })
    await glide(page, page.getByTestId('wizard-mic-status'))
    await page.waitForTimeout(500)
    await zoomOut(page)

    await clickLike(page, page.getByTestId('wizard-next'))
    await expect(page.getByTestId('wizard-step-volume-keys')).toBeVisible()
    const allow = page.getByTestId('wizard-volume-allow')
    await zoomTo(page, page.getByTestId('wizard-step-volume-keys'), {
      scale: 1.5,
      say: 'Allow the volume keys, or decide later',
    })
    await page.waitForTimeout(300)
    // The step stays open: it lists what to press in System Settings.
    await clickLike(page, allow)
    await clickLike(page, page.getByTestId('wizard-volume-later'))
    await expect(page.getByTestId('wizard-step-correction')).toBeVisible()

    await zoomTo(page, wizard.getByRole('radiogroup', { name: 'How to correct your sound' }), {
      scale: 1.5,
      say: 'Choose how to correct your sound',
    })
    await clickLike(page, wizard.getByRole('radio', { name: 'Measure my room' }))
    await zoomOut(page)
    await clickLike(page, page.getByTestId('wizard-next'))
    await expect(page.getByTestId('wizard-step-finish')).toBeVisible()
    await page.waitForTimeout(300)
  })
})
