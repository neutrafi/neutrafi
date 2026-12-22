import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { AppShell } from './AppShell'
import { AppearanceProvider } from '@/components/AppearanceProvider'

describe('AppShell signal strip', () => {
  it('shows the sample rate without a hard-coded bit depth', () => {
    render(
      <AppearanceProvider>
        <AppShell
          activeTab="home"
          onTabChange={() => {}}
          profile={{ id: 'flat', name: 'Flat', meta: 'No correction', kind: 'flat' }}
          onProfileSelect={() => {}}
          statusLabel="Off · Original sound"
          statusTone="danger"
          sampleRate={44100}
        >
          <div />
        </AppShell>
      </AppearanceProvider>,
    )

    expect(screen.getByText('44.1 kHz')).toBeInTheDocument()
    expect(screen.queryByText(/24-bit/)).not.toBeInTheDocument()
    expect(screen.getByRole('group', { name: /Signal path/ })).toBeInTheDocument()
  })
})
