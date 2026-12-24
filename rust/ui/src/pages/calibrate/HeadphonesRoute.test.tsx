import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { HeadphonesRoute } from './HeadphonesRoute'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { seedProfiles } from '@/lib/profiles'
import type { HeadphoneCorrection, Profile } from '@/types'

const synthetic = `Preamp: -6.0 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.700
Filter 2: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200`

beforeEach(() => {
  resetMockBackend()
})

function upload(text: string, name = 'synthetic-parametric.txt') {
  const input = screen.getByTestId('headphone-file') as HTMLInputElement
  fireEvent.change(input, {
    target: { files: [new File([text], name, { type: 'text/plain' })] },
  })
}

describe('HeadphonesRoute headphone import', () => {
  it('renders line-numbered import errors', async () => {
    render(
      <AppearanceProvider>
        <HeadphonesRoute
          onBack={vi.fn()}
          onSaveAsProfile={vi.fn()}
          onMakeActive={vi.fn()}
          activeProfileId={null}
        />
      </AppearanceProvider>,
    )

    upload('Filter 1: ON PK Fc nope Hz Gain 3 dB Q 1.0', 'broken.txt')

    const errors = await screen.findByTestId('import-errors')
    expect(errors).toHaveTextContent('Could not import this file')
    expect(errors).toHaveTextContent('Line 1')
    expect(errors).toHaveTextContent('missing or invalid Fc frequency')
    expect(screen.queryByTestId('import-preview')).not.toBeInTheDocument()
  })

  it('states the headphone caps and names the limit in a line error', async () => {
    render(
      <AppearanceProvider>
        <HeadphonesRoute
          onBack={vi.fn()}
          onSaveAsProfile={vi.fn()}
          onMakeActive={vi.fn()}
          activeProfileId={null}
        />
      </AppearanceProvider>,
    )

    expect(screen.getByText('Boost is limited to +20 dB and cut to −20 dB.')).toBeInTheDocument()
    upload('Filter 1: ON PK Fc 1000 Hz Gain 21.0 dB Q 1.0', 'too-loud.txt')

    const errors = await screen.findByTestId('import-errors')
    expect(errors).toHaveTextContent('Line 1')
    expect(errors).toHaveTextContent('headphone correction range -20..+20 dB')
  })

  it('previews a valid import and saves it as a profile', async () => {
    const onSaveAsProfile = vi.fn(async (correction: HeadphoneCorrection): Promise<Profile> => ({
      ...seedProfiles()[0],
      id: 'headphone-test',
      name: `Headphones · ${correction.modelName}`,
      correction: { mode: 'headphone', ...correction },
    }))
    render(
      <AppearanceProvider>
        <HeadphonesRoute
          onBack={vi.fn()}
          onSaveAsProfile={onSaveAsProfile}
          onMakeActive={vi.fn()}
          activeProfileId={null}
        />
      </AppearanceProvider>,
    )

    fireEvent.change(screen.getByLabelText('Model name'), {
      target: { value: 'Synthetic Import' },
    })
    upload(synthetic)

    expect(await screen.findByTestId('import-preview')).toBeInTheDocument()
    expect(screen.getByText('2 parametric bands')).toBeInTheDocument()
    expect(screen.getByRole('img', { name: 'Imported headphone correction' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Save as profile' }))

    expect(await screen.findByTestId('import-saved')).toHaveTextContent(
      'Headphones · Synthetic Import',
    )
    expect(onSaveAsProfile).toHaveBeenCalledTimes(1)
    expect(onSaveAsProfile.mock.calls[0][0]).toMatchObject({
      modelName: 'Synthetic Import',
      kind: 'parametric',
      source: 'synthetic-parametric.txt',
    })
  })

  it.each([
    ['curve.txt', 'GraphicEQ: 31 3; 1000 0; 16000 -2'],
    ['curve.csv', '31,3\n1000,0\n16000,-2'],
  ])('says that ten bands play the curve of %s', async (name, text) => {
    render(
      <AppearanceProvider>
        <HeadphonesRoute
          onBack={vi.fn()}
          onSaveAsProfile={vi.fn()}
          onMakeActive={vi.fn()}
          activeProfileId={null}
        />
      </AppearanceProvider>,
    )

    upload(text, name)
    expect(await screen.findByTestId('import-preview')).toHaveTextContent(
      '3 points of a curve. Ten bands play it, exact at their own frequencies, up to ±20 dB.',
    )
    expect(screen.queryByText(/nothing is fitted/)).not.toBeInTheDocument()

    upload(synthetic)
    expect(await screen.findByText('2 parametric bands')).toBeInTheDocument()
    expect(screen.getByTestId('import-preview')).not.toHaveTextContent('Ten bands play it')
  })

  it('shows the saved profile as active and restores Make active after a switch', async () => {
    const saved: Profile = {
      ...seedProfiles()[0],
      id: 'headphone-test',
      name: 'Headphones · Synthetic Import',
    }
    const onMakeActive = vi.fn<(profile: Profile) => Promise<void>>(async () => {})
    const activateSpy = vi.spyOn(api, 'profileActivate')
    function Harness() {
      const [active, setActive] = useState<string | null>('studio-room')
      return (
        <>
          <button type="button" onClick={() => setActive('studio-room')}>
            Switch away
          </button>
          <HeadphonesRoute
            onBack={vi.fn()}
            activeProfileId={active}
            onSaveAsProfile={async () => {
              setActive(saved.id)
              return saved
            }}
            onMakeActive={async (profile) => {
              await onMakeActive(profile)
              setActive(profile.id)
            }}
          />
        </>
      )
    }
    render(
      <AppearanceProvider>
        <Harness />
      </AppearanceProvider>,
    )

    upload(synthetic)
    expect(await screen.findByTestId('import-preview')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Save as profile' }))

    expect(
      await screen.findByText('Headphones · Synthetic Import is the active profile.'),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Make active' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Switch away' }))
    const makeActive = await screen.findByRole('button', { name: 'Make active' })
    fireEvent.click(makeActive)
    await waitFor(() => expect(onMakeActive).toHaveBeenCalledWith(saved))
    expect(activateSpy).not.toHaveBeenCalled()
    expect(
      await screen.findByText('Headphones · Synthetic Import is the active profile.'),
    ).toBeInTheDocument()
  })
})
