import { useState } from 'react'
import { AlertTriangle, Check, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Segmented } from './shared'
import type { MicImport } from './MicStep'
import { guessSetup, rememberMicForDevice } from '@/lib/deviceHints'
import type { MicLibrary, SavedMic } from '@/lib/micLibrary'
import type { MeasureInputDevice } from '@/lib/measureApi'
import {
  MIC_FILES,
  type MicSource,
  type SurveyChannelMode,
  type SurveyEngine,
  type SurveyState,
  type TimingReference,
} from '@/lib/survey'

interface ChangeSetupSheetProps {
  state: SurveyState
  engine: SurveyEngine
  micImport: MicImport
  phoneName: string | null
  onClose: () => void
}

/** `null` keeps the file in use; 'native' drops it; a saved mic is imported. */
type MicChoice = null | 'native' | { saved: SavedMic }

const TRANSPORT_LABELS: Record<string, string> = {
  usb: 'USB',
  builtIn: 'Built in',
  thunderbolt: 'Thunderbolt',
  fireWire: 'FireWire',
}

function transportLabel(transport: string): string {
  return TRANSPORT_LABELS[transport] ?? transport
}

function deviceSub(device: MeasureInputDevice, library: MicLibrary): string {
  const origin = transportLabel(device.transport)
  if (device.transport === 'builtIn') return origin
  const guess = guessSetup([device], library)
  return `${origin} · ${guess.savedMic ? 'calibration file found' : 'flat mic assumed'}`
}

/**
 * "Change setup": today's setup and microphone pickers in one sheet, per the
 * v2 board. Picks are buffered and only applied on Done, so Cancel discards.
 */
export function ChangeSetupSheet({
  state,
  engine,
  micImport,
  phoneName,
  onClose,
}: ChangeSetupSheetProps) {
  const { draft } = state
  const [micSource, setMicSource] = useState<MicSource>(draft.setup.micSource ?? 'device')
  const [inputUid, setInputUid] = useState(draft.setup.inputUid)
  const [micChoice, setMicChoice] = useState<MicChoice>(null)
  const [outputPair, setOutputPair] = useState(draft.setup.outputPair ?? 0)
  const [channelMode, setChannelMode] = useState<SurveyChannelMode>(draft.setup.channelMode)
  const [timing, setTiming] = useState<TimingReference>(draft.setup.timing)
  const [name, setName] = useState(draft.name)
  const [seat, setSeat] = useState(draft.seat)
  const [error, setError] = useState<string | null>(null)

  const imported = draft.micId === 'imported' ? (draft.importedMic ?? null) : null
  const activeSaved =
    (imported && micImport.library.mics.find((mic) => mic.fileName === imported.fileName)) ?? null
  const shownChoice: 'native' | SavedMic =
    micChoice === null
      ? (activeSaved ?? 'native')
      : micChoice === 'native'
        ? 'native'
        : micChoice.saved

  const apply = async () => {
    if (micSource === 'device' && inputUid !== draft.setup.inputUid) engine.setInput(inputUid)
    engine.setSetup({
      micSource,
      outputPair,
      channelMode,
      timing,
      ...(timing !== draft.setup.timing ? { timingTested: false } : {}),
      name,
      seat,
    })
    // A calibration file belongs to one mic, so switching to or from the phone drops it.
    if (micSource !== (draft.setup.micSource ?? 'device') && micChoice === null) {
      if (draft.micId !== 'native') engine.setMic('native', draft.orientation)
    } else if (micChoice === 'native') {
      if (draft.micId !== 'native') engine.setMic('native', draft.orientation)
      rememberMicForDevice(inputUid, null)
    } else if (micChoice && micChoice.saved.fileName !== (imported?.fileName ?? null)) {
      const ok = await micImport.importText(
        micChoice.saved.calibrationText,
        micChoice.saved.fileName,
      )
      if (!ok) {
        setError('That file could not be used as a microphone calibration.')
        return
      }
      rememberMicForDevice(inputUid, micChoice.saved.id)
    }
    onClose()
  }

  return (
    <div className="fixed inset-0 z-[var(--nf-z-dialog)] flex items-center justify-center p-4">
      <div
        className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
        onClick={onClose}
        aria-hidden="true"
      />
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="change-setup-title"
        aria-describedby="change-setup-copy"
        data-testid="change-setup-sheet"
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.stopPropagation()
            onClose()
          }
        }}
        className="nf-dialog relative z-10 max-h-[90vh] w-full max-w-[680px] overflow-y-auto p-6 animate-nf-rise-in"
      >
        <h2 id="change-setup-title" className="text-[17px] font-semibold leading-6">
          Change setup
        </h2>
        <p
          id="change-setup-copy"
          className="mt-1.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
        >
          Pick what Neutrafi uses for this measurement.
        </p>

        <p className="nf-eyebrow mt-5">Microphone</p>
        <div
          className="mt-2 space-y-2"
          role="radiogroup"
          aria-label="Measurement microphone"
          data-testid="change-setup-mics"
        >
          {state.inputs.map((device) => (
            <button
              key={device.uid}
              type="button"
              role="radio"
              aria-checked={micSource === 'device' && inputUid === device.uid}
              onClick={() => {
                setMicSource('device')
                setInputUid(device.uid)
              }}
              className="nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left"
            >
              <span
                className="nf-radio mt-0.5"
                data-checked={micSource === 'device' && inputUid === device.uid}
                aria-hidden="true"
              >
                {micSource === 'device' && inputUid === device.uid && (
                  <Check className="h-2.5 w-2.5" />
                )}
              </span>
              <span className="min-w-0 flex-1">
                <span className="text-[12px] font-semibold">{device.name}</span>
                <span className="mt-0.5 block font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                  {deviceSub(device, micImport.library)}
                </span>
              </span>
            </button>
          ))}
          <button
            type="button"
            role="radio"
            aria-checked={micSource === 'phone'}
            onClick={() => setMicSource('phone')}
            className="nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left"
          >
            <span
              className="nf-radio mt-0.5"
              data-checked={micSource === 'phone'}
              aria-hidden="true"
            >
              {micSource === 'phone' && <Check className="h-2.5 w-2.5" />}
            </span>
            <span className="min-w-0 flex-1">
              <span className="text-[12px] font-semibold">{phoneName ?? 'Your phone'}</span>
              <span className="mt-0.5 block font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                {`Neutrafi Remote · ${imported ? 'calibration file found' : 'uncalibrated phone'}`}
              </span>
            </span>
          </button>
        </div>

        <p className="nf-eyebrow mt-5">Calibration file</p>
        <div className="mt-2 space-y-2" role="radiogroup" aria-label="Microphone calibration file">
          {MIC_FILES.map((mic) => (
            <button
              key={mic.id}
              type="button"
              role="radio"
              aria-checked={shownChoice === 'native'}
              onClick={() => setMicChoice('native')}
              className="nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left"
            >
              <span
                className="nf-radio mt-0.5"
                data-checked={shownChoice === 'native'}
                aria-hidden="true"
              >
                {shownChoice === 'native' && <Check className="h-2.5 w-2.5" />}
              </span>
              <span className="min-w-0 flex-1">
                <span className="text-[12px] font-semibold">
                  {mic.model} · {mic.note}
                </span>
              </span>
            </button>
          ))}
          {micImport.library.mics.map((mic) => {
            const active = shownChoice !== 'native' && shownChoice.id === mic.id
            return (
              <button
                key={mic.id}
                type="button"
                role="radio"
                aria-checked={active}
                onClick={() => setMicChoice({ saved: mic })}
                className="nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left"
              >
                <span className="nf-radio mt-0.5" data-checked={active} aria-hidden="true">
                  {active && <Check className="h-2.5 w-2.5" />}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="text-[12px] font-semibold">{mic.model}</span>
                  <span className="mt-0.5 block font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                    {mic.serial ? `serial ${mic.serial} · ` : ''}
                    {mic.orientation ?? 0}° · {mic.range}
                  </span>
                  <span className="mt-0.5 block text-[11px] text-[var(--nf-color-text-secondary)]">
                    {mic.fileName}
                  </span>
                </span>
              </button>
            )
          })}
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2">
          <Button
            variant="secondary"
            size="sm"
            onClick={micImport.openPicker}
            disabled={micImport.importing}
          >
            <Upload className="h-3.5 w-3.5" aria-hidden="true" />
            {micImport.importing ? 'Importing…' : 'Import calibration file'}
          </Button>
          <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            Saved with the room profile
          </span>
        </div>
        {(micImport.importError || error) && (
          <p
            className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
            role="alert"
          >
            <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            {micImport.importError ?? error}
          </p>
        )}

        <div className="mt-5 grid gap-4 sm:grid-cols-2">
          <div>
            <p className="nf-eyebrow">Output</p>
            <p className="mt-2 text-[13px] font-semibold">{draft.setup.output || '—'}</p>
          </div>
          <div>
            <label className="nf-label text-[11px]" htmlFor="survey-output-pair">
              Speakers
            </label>
            <select
              id="survey-output-pair"
              className="nf-select mt-1 h-8 w-full"
              value={outputPair}
              onChange={(event) => setOutputPair(Number(event.target.value))}
            >
              {Array.from(
                { length: Math.max(1, Math.floor((draft.setup.outputChannels ?? 0) / 2)) },
                (_, index) => (
                  <option key={index} value={index * 2}>
                    Outputs {index * 2 + 1} and {index * 2 + 2}
                  </option>
                ),
              )}
            </select>
          </div>
        </div>

        <div className="mt-4">
          <p className="nf-label text-[11px]">Measurement channels</p>
          <div className="mt-1">
            <Segmented
              label="Measurement channels"
              value={channelMode}
              options={[
                { value: 'stereo', label: 'Left then right' },
                { value: 'both', label: 'Both together' },
              ]}
              onChange={setChannelMode}
            />
          </div>
          <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {channelMode === 'stereo'
              ? 'Each position is swept on the left speaker, then the right. Both responses are stored and designed separately.'
              : 'One sweep plays through both selected outputs. The summed response is applied to both channels.'}
          </p>
        </div>

        <div className="mt-4">
          <p className="nf-eyebrow">Advanced · Timing</p>
          <div className="mt-2">
            <Segmented
              label="Timing reference"
              value={timing}
              options={[
                { value: 'acoustic', label: 'Automatic (acoustic)' },
                { value: 'loopback', label: 'Loopback cable' },
                { value: 'none', label: 'None · magnitude only' },
              ]}
              onChange={setTiming}
            />
          </div>
        </div>

        <div className="mt-5 grid gap-4 sm:grid-cols-2">
          <div>
            <label className="nf-label text-[11px]" htmlFor="survey-name">
              Name
            </label>
            <Input
              id="survey-name"
              className="mt-1"
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <div>
            <label className="nf-label text-[11px]" htmlFor="survey-seat">
              Seat
            </label>
            <select
              id="survey-seat"
              className="nf-select mt-1 h-8 w-full"
              value={seat}
              onChange={(event) => setSeat(event.target.value)}
            >
              <option>Main seat</option>
              <option>Sofa</option>
              <option>Mix position</option>
            </select>
          </div>
        </div>

        <div className="mt-5 flex justify-end gap-2 border-t border-[var(--nf-color-border-subtle)] pt-4">
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button size="sm" onClick={() => void apply()} disabled={micImport.importing}>
            Done
          </Button>
        </div>
      </div>
    </div>
  )
}
