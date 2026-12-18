import { render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { call } from '@/lib/api'
import { UiErrorBoundary } from './UiErrorBoundary'

vi.mock('@/lib/api', () => ({ call: vi.fn(() => Promise.resolve(undefined)) }))

function Broken(): never {
  throw new Error('render failed')
}

afterEach(() => {
  vi.restoreAllMocks()
  vi.mocked(call).mockClear()
})

describe('UiErrorBoundary', () => {
  it('renders its children when nothing fails', () => {
    render(
      <UiErrorBoundary>
        <p>Home</p>
      </UiErrorBoundary>,
    )
    expect(screen.getByText('Home')).toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('shows a Reload fallback and logs the error', () => {
    // React logs caught render errors to the console; keep the test output quiet.
    vi.spyOn(console, 'error').mockImplementation(() => undefined)
    render(
      <UiErrorBoundary>
        <Broken />
      </UiErrorBoundary>,
    )
    expect(screen.getByRole('alert')).toHaveTextContent('Neutrafi hit a problem')
    expect(screen.getByRole('button', { name: 'Reload' })).toBeInTheDocument()
    expect(call).toHaveBeenCalledWith(
      'log_ui_error',
      expect.objectContaining({
        report: expect.objectContaining({ kind: 'boundary', message: 'render failed' }),
      }),
    )
  })
})
