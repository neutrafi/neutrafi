import { render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import * as diag from '@/lib/diagnosticsApi'
import { DropoutsCard } from './DropoutsCard'

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsDropouts: vi.fn(),
}))

function counting(overloads: number | null) {
  vi.mocked(diag.diagnosticsDropouts).mockResolvedValue({
    available: true,
    launchedAt: '2026-12-19T10:00:00Z',
    counts: { overloads, underruns: 0, panics: 0 },
  })
}

it('explains and shows overloads where Core Audio counts them', async () => {
  counting(0)
  render(<DropoutsCard />)
  expect(await screen.findByTestId('dropouts-overloads')).toHaveTextContent('0')
  expect(screen.getByText(/Core Audio missed a processing deadline/)).toBeInTheDocument()
})

it('shows no overload count where nothing counts them', async () => {
  counting(null)
  render(<DropoutsCard />)
  expect(await screen.findByTestId('dropouts-underruns')).toHaveTextContent('0')
  expect(screen.queryByTestId('dropouts-overloads')).not.toBeInTheDocument()
  expect(screen.queryByText(/Core Audio/)).not.toBeInTheDocument()
  expect(screen.getByText('No dropouts so far.')).toBeInTheDocument()
})
