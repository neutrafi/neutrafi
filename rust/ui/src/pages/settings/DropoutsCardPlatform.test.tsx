import { render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as diag from '@/lib/diagnosticsApi'
import * as hostApi from '@/lib/hostApi'
import { DropoutsCard } from './DropoutsCard'

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsDropouts: vi.fn(async () => ({
    available: true,
    launchedAt: '2026-12-19T10:00:00Z',
    counts: { overloads: 0, underruns: 0, panics: 0 },
  })),
}))

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostPermissions: vi.fn(),
}))

const OVERLOAD_COPY = 'Overloads: Core Audio missed a processing deadline.'

function permsFor(platform: string) {
  vi.mocked(hostApi.hostPermissions).mockResolvedValue({
    microphone: 'notDetermined',
    systemAudio: 'notDetermined',
    platform,
    canOpenSettings: false,
    liveCorrection: platform !== 'windows',
    roomMeasurement: platform !== 'windows',
  } as unknown as hostApi.HostPermissions)
}

describe('DropoutsCard overload wording by platform', () => {
  beforeEach(() => {
    vi.mocked(diag.diagnosticsDropouts).mockClear()
  })

  it('keeps the Core Audio overload sentence on macOS', async () => {
    permsFor('macos')
    render(<DropoutsCard />)
    await waitFor(() => expect(screen.getByText(/Overloads:/)).toBeInTheDocument())
    expect(screen.getByText(/Core Audio missed a processing deadline/)).toBeInTheDocument()
  })

  it('does not describe Core Audio on Linux or Windows', async () => {
    permsFor('linux')
    render(<DropoutsCard />)
    await waitFor(() => expect(screen.getByTestId('dropouts-card')).toBeInTheDocument())
    await waitFor(() => expect(hostApi.hostPermissions).toHaveBeenCalled())
    expect(screen.queryByText(OVERLOAD_COPY)).not.toBeInTheDocument()
    expect(screen.queryByText(/Core Audio/)).not.toBeInTheDocument()
  })
})
