import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { loadMicLibrary, saveMicLibrary, type SavedMic } from '@/lib/micLibrary'
import { roomPhoneTransfer } from '@/lib/roomApi'
import { recordCalibrationTake } from '@/lib/phoneCalibration'
import { createDraft, createInitialState, type SurveyState } from '@/lib/survey'
import type { MeasureInputDevice } from '@/lib/measureApi'
import { PhoneCalibrationPanel } from './PhoneCalibrationPanel'

vi.mock('@/lib/roomApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/roomApi')>()),
  roomPhoneTransfer: vi.fn(),
}))

vi.mock('@/lib/phoneCalibration', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/phoneCalibration')>()),
  recordCalibrationTake: vi.fn(),
}))

const FILE_TEXT = '* Neutrafi phone mic calibration\n100.00 1.00\n1000.00 0.00\n'

const umik: MeasureInputDevice = {
  uid: 'umik-1-uid',
  name: 'UMIK-1',
  inputChannels: 1,
  outputChannels: 0,
  transport: 'usb',
  nominalSampleRate: 48_000,
  availableSampleRates: [48_000],
  isDefault: true,
}

function phoneState(patch: Partial<SurveyState> = {}): SurveyState {
  return {
    ...createInitialState(createDraft()),
    phone: 'paired',
    inputs: [umik],
    ...patch,
  }
}

function renderPanel(
  {
    state = phoneState(),
    phoneName = 'Test Phone',
  }: { state?: SurveyState; phoneName?: string | null } = {},
  importText = vi.fn(async () => true),
) {
  render(
    <AppearanceProvider>
      <PhoneCalibrationPanel
        state={state}
        phoneName={phoneName}
        library={loadMicLibrary()}
        importText={importText}
      />
    </AppearanceProvider>,
  )
  return { importText }
}

beforeEach(() => {
  window.localStorage.clear()
  vi.mocked(roomPhoneTransfer).mockReset()
  vi.mocked(recordCalibrationTake).mockReset()
})

describe('PhoneCalibrationPanel', () => {
  it('records three take pairs, then makes and saves the file', async () => {
    vi.mocked(recordCalibrationTake)
      .mockResolvedValueOnce('h1')
      .mockResolvedValueOnce('h2')
      .mockResolvedValueOnce('h3')
      .mockResolvedValueOnce('h4')
      .mockResolvedValueOnce('h5')
      .mockResolvedValueOnce('h6')
    vi.mocked(roomPhoneTransfer).mockResolvedValue({
      fileText: FILE_TEXT,
      points: [
        { hz: 100, db: 1 },
        { hz: 1000, db: 0 },
      ],
      spreadDb: 0.5,
      repeatDb: 0.2,
      takes: 3,
    })

    const { importText } = renderPanel()

    for (let index = 0; index < 6; index += 1) {
      await waitFor(() => expect(screen.getByTestId('phone-cal-record')).toBeEnabled())
      fireEvent.click(screen.getByTestId('phone-cal-record'))
    }

    fireEvent.click(await screen.findByTestId('phone-cal-make'))
    await waitFor(() => expect(roomPhoneTransfer).toHaveBeenCalledTimes(1))
    expect(roomPhoneTransfer).toHaveBeenCalledWith(
      expect.objectContaining({
        referenceHandles: ['h1', 'h3', 'h5'],
        phoneHandles: ['h2', 'h4', 'h6'],
        phoneName: 'Test Phone',
      }),
    )

    fireEvent.click(await screen.findByTestId('phone-cal-save'))
    await waitFor(() =>
      expect(importText).toHaveBeenCalledWith(FILE_TEXT, 'Test Phone calibration.txt'),
    )
    expect(loadMicLibrary().mics).toHaveLength(1)
    expect(loadMicLibrary().mics[0].model).toBe('Test Phone')
  })

  it('uses a saved file for the same phone', () => {
    const saved: SavedMic = {
      id: 'Test Phone-1',
      model: 'Test Phone',
      serial: null,
      orientation: null,
      sensitivityDb: null,
      range: '100–1000 Hz',
      points: 2,
      fileName: 'Test Phone calibration.txt',
      calibrationText: FILE_TEXT,
      addedAt: '2026-01-01T00:00:00.000Z',
    }
    saveMicLibrary({ mics: [saved], defaultId: saved.id })

    const { importText } = renderPanel()

    expect(importText).toHaveBeenCalledWith(FILE_TEXT, saved.fileName)
  })

  it('does not make the phone calibration the wired default on a fresh library', async () => {
    vi.mocked(recordCalibrationTake)
      .mockResolvedValueOnce('h1')
      .mockResolvedValueOnce('h2')
      .mockResolvedValueOnce('h3')
      .mockResolvedValueOnce('h4')
      .mockResolvedValueOnce('h5')
      .mockResolvedValueOnce('h6')
    vi.mocked(roomPhoneTransfer).mockResolvedValue({
      fileText: FILE_TEXT,
      points: [
        { hz: 100, db: 1 },
        { hz: 1000, db: 0 },
      ],
      spreadDb: 0.5,
      repeatDb: 0.2,
      takes: 3,
    })

    renderPanel()
    expect(loadMicLibrary().defaultId).toBeNull()
    for (let index = 0; index < 6; index += 1) {
      await waitFor(() => expect(screen.getByTestId('phone-cal-record')).toBeEnabled())
      fireEvent.click(screen.getByTestId('phone-cal-record'))
    }
    fireEvent.click(await screen.findByTestId('phone-cal-make'))
    fireEvent.click(await screen.findByTestId('phone-cal-save'))

    await waitFor(() => expect(loadMicLibrary().mics).toHaveLength(1))
    expect(loadMicLibrary().defaultId).toBeNull()
  })

  it('asks for a measurement mic when none is connected', () => {
    renderPanel({ state: phoneState({ inputs: [] }) })

    expect(
      screen.getByText('Connect a measurement mic to this computer to calibrate the phone.'),
    ).toBeInTheDocument()
  })
})
