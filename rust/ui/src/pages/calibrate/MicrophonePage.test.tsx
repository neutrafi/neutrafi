import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { MicrophonePage } from './MicrophonePage'

const VALID = `# UMIK-1 serial 7012345, 90 degrees
# Sensitivity: -38.0 dB
20 -0.42
50 -0.28
100 -0.11
1000 0.00
20000 -1.02`

function renderPage() {
  return render(
    <AppearanceProvider>
      <MicrophonePage onBack={() => undefined} />
    </AppearanceProvider>,
  )
}

beforeEach(() => {
  localStorage.clear()
})

describe('MicrophonePage saved mics', () => {
  it('still lists an imported mic after the page unmounts', async () => {
    const view = renderPage()

    fireEvent.change(screen.getByTestId('mic-file-input'), {
      target: { files: [new File([VALID], 'umik-1_90deg.txt', { type: 'text/plain' })] },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Save microphone' }))
    expect(await screen.findByText('UMIK-1')).toBeInTheDocument()

    expect(screen.getByTestId('mic-row-curve')).toBeInTheDocument()
    expect(await screen.findByText(/SHA-256 [0-9a-f]{4}/)).toBeInTheDocument()

    view.unmount()

    renderPage()
    expect(await screen.findByText('UMIK-1')).toBeInTheDocument()
    expect(screen.getByTestId('mic-row-curve')).toBeInTheDocument()
    expect(await screen.findByText(/umik-1_90deg\.txt · SHA-256 [0-9a-f]{4}/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Default' })).toBeInTheDocument()
  })

  it('still reads an older saved mic without a hash', async () => {
    localStorage.setItem(
      'neutrafi.mics.v1',
      JSON.stringify({
        mics: [
          {
            id: 'old-1',
            model: 'Old Mic',
            serial: null,
            orientation: null,
            sensitivityDb: null,
            range: 'Relative only',
            points: 2,
            fileName: 'old.txt',
            calibrationText: VALID,
            addedAt: '2025-01-01T00:00:00.000Z',
          },
        ],
        defaultId: 'old-1',
      }),
    )
    renderPage()
    expect(await screen.findByText('Old Mic')).toBeInTheDocument()
    expect(screen.queryByText(/SHA-256/)).toBeNull()
    expect(screen.getByTestId('mic-row-curve')).toBeInTheDocument()
  })
})
