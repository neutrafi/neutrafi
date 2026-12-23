import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { defaultBand, defaultSettings } from '@/lib/eq'
import type { ImportSource } from '@/lib/eqLibrary'
import type { EqImport, HeadphoneCorrection } from '@/types'
import { ImportSheet } from './ImportSheet'

function renderSheet(props: Parameters<typeof ImportSheet>[0]) {
  return render(
    <AppearanceProvider>
      <ImportSheet {...props} />
    </AppearanceProvider>,
  )
}

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    eqImportPreview: vi.fn(),
    eqLibrarySave: vi.fn(),
    setSettings: vi.fn(),
  }
})

const correction: HeadphoneCorrection = {
  modelName: 'HD 650',
  source: 'AutoEQ',
  fileSha256: 'b'.repeat(64),
  kind: 'parametric',
  bands: [defaultBand()],
  points: [],
  preampDb: -4,
}

function previewWith(overrides: Partial<EqImport>): EqImport {
  const eq = defaultSettings()
  eq.preampDb = -6.2
  eq.parametric = { ...eq.parametric, bands: [defaultBand(), defaultBand()] }
  return {
    format: 'apo',
    formatLabel: 'Equalizer APO config',
    sha256: 'a'.repeat(64),
    eq,
    filterCount: 2,
    pointCount: 0,
    maxFilters: 16,
    overBudget: false,
    skipped: [{ line: 3, command: 'Include', reason: 'other files are not read' }],
    correction: null,
    correctionError: 'gain 24 dB is outside the headphone correction range -20..+20 dB',
    ...overrides,
  }
}

const source: ImportSource = {
  text: 'Preamp: -6.2 dB',
  name: 'Desk speakers.txt',
  size: 2100,
  origin: 'dropped',
}

describe('ImportSheet', () => {
  beforeEach(() => {
    vi.mocked(api.eqImportPreview).mockReset()
    vi.mocked(api.eqLibrarySave).mockReset()
    vi.mocked(api.setSettings).mockReset()
  })

  it('shows the detected format and the lines it skipped, with line numbers', async () => {
    vi.mocked(api.eqImportPreview).mockResolvedValue(previewWith({}))
    renderSheet({ initial: source, onClose: vi.fn(), onImport: vi.fn() })

    expect(await screen.findByTestId('eq-import-format')).toHaveTextContent(
      'Detected: Equalizer APO config',
    )
    expect(screen.getByText('Desk speakers.txt')).toBeInTheDocument()
    expect(screen.getByTestId('eq-import-skipped')).toHaveTextContent('1 line skipped')
    expect(screen.getByText('Line 3 · Include: other files are not read')).toBeInTheDocument()
    expect(api.eqImportPreview).toHaveBeenCalledWith(source.text, 'Desk speakers.txt')
  })

  it('offers Correction only when the file holds one, and Apply passes the chosen target', async () => {
    vi.mocked(api.eqImportPreview).mockResolvedValue(previewWith({ correction }))
    const onImport = vi.fn(async () => undefined)
    renderSheet({ initial: source, onClose: vi.fn(), onImport })

    const eqOption = await screen.findByRole('radio', { name: /EQ/ })
    const correctionRadio = screen.getByRole('radio', { name: /Correction for this output/ })
    expect(eqOption).toBeChecked()
    expect(correctionRadio).toBeEnabled()

    fireEvent.click(correctionRadio)
    fireEvent.click(screen.getByRole('button', { name: 'Import 2 filters' }))

    await waitFor(() => expect(onImport).toHaveBeenCalledTimes(1))
    expect(onImport).toHaveBeenCalledWith(
      expect.objectContaining({
        target: 'correction',
        autoPreamp: true,
        source,
        preview: expect.objectContaining({ format: 'apo' }),
      }),
    )
    expect(api.setSettings).not.toHaveBeenCalled()
  })

  it('states the caps for each kind: headphone imports ±20 dB, room correction +6 / −12 dB', async () => {
    vi.mocked(api.eqImportPreview).mockResolvedValue(previewWith({ correction }))
    renderSheet({ initial: source, onClose: vi.fn(), onImport: vi.fn(async () => undefined) })

    await screen.findByRole('radio', { name: /EQ/ })
    expect(
      screen.getByText(
        'Saves a headphone-correction profile and switches to it. Headphone imports: up to ±20 dB. Room correction: +6 / −12 dB.',
      ),
    ).toBeInTheDocument()
  })

  it('lists the graphic bands of our own export next to the filters', async () => {
    const eq = defaultSettings()
    eq.graphic.bandsDb[5] = 3
    eq.parametric.bands = [defaultBand()]
    vi.mocked(api.eqImportPreview).mockResolvedValue(previewWith({ eq }))
    renderSheet({ initial: source, onClose: vi.fn(), onImport: vi.fn() })
    await screen.findByTestId('eq-import-format')
    expect(screen.getAllByText(/graphic band/)).toHaveLength(1)
  })

  it('disables Correction when the file has no correction', async () => {
    vi.mocked(api.eqImportPreview).mockResolvedValue(previewWith({}))
    renderSheet({ initial: source, onClose: vi.fn(), onImport: vi.fn() })
    await screen.findByTestId('eq-import-format')
    expect(screen.getByRole('radio', { name: /Correction for this output/ })).toBeDisabled()
  })

  it('Cancel closes without importing or changing anything', async () => {
    vi.mocked(api.eqImportPreview).mockResolvedValue(previewWith({ correction }))
    const onClose = vi.fn()
    const onImport = vi.fn(async () => undefined)
    renderSheet({ initial: source, onClose, onImport })
    await screen.findByTestId('eq-import-format')

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(onClose).toHaveBeenCalledTimes(1)
    expect(onImport).not.toHaveBeenCalled()
    expect(api.setSettings).not.toHaveBeenCalled()
    expect(api.eqLibrarySave).not.toHaveBeenCalled()
  })

  it('shows the backend error with its line and does not offer Apply', async () => {
    vi.mocked(api.eqImportPreview).mockRejectedValue(
      Object.assign(new api.ApiError({ code: 'eq.import', message: 'bad gain', line: 2 })),
    )
    renderSheet({ initial: source, onClose: vi.fn(), onImport: vi.fn() })
    expect(await screen.findByTestId('eq-import-error')).toHaveTextContent('Line 2: Bad gain')
    expect(screen.queryByRole('button', { name: /^Import/ })).not.toBeInTheDocument()
  })
})
