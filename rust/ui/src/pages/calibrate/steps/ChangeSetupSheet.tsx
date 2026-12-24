import { useState } from 'react'
import { AlertTriangle, Check, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Input } from '@/components/ui/input'
import { Segmented } from './shared'
import type { MicImport } from './MicStep'
import { calibrationFileFor, rememberMicForDevice } from '@/lib/deviceHints'
import { savedMicFor, type MicLibrary, type SavedMic } from '@/lib/micLibrary'
import type { MeasureInputDevice } from '@/lib/measureApi'
import { connectionPrefix } from '@/lib/outputsApi'
import {
  MIC_FILES,
  capturedPoints,
  type MicSource,
  type SurveyChannelMode,
  type SurveyEngine,
  type SurveyState,
  type TimingReference,
} from '@/lib/survey'
import { currentMicFile, micKey, phoneRateConflict } from '@/lib/survey/surveyMic'

interface ChangeSetupSheetProps {
  state: SurveyState
  engine: SurveyEngine
  micImport: MicImport
  phoneName: string | null
  /** The phone's own calibration file, which the survey uses without asking. */
  phoneFile: SavedMic | null
  onClose: () => void
}

/** `null` keeps the file in use; 'native' drops it; a saved mic is imported. */
type MicChoice = null | 'native' | { saved: SavedMic }

function deviceSub(device: MeasureInputDevice, library: MicLibrary): string {
  if (device.transport === 'builtIn') return 'Built-in'
  const file = calibrationFileFor(device, library)
  return `${connectionPrefix(device)}${file ? 'calibration file found' : 'flat mic assumed'}`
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
  phoneFile,
  onClose,
}: ChangeSetupSheetProps) {
  const { draft } = state
  const measured = capturedPoints(state).length > 0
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
  const usesPhone = draft.setup.micSource === 'phone'
  const phoneConflict = usesPhone ? null : phoneRateConflict(draft)
  const picksPhone = micSource === 'phone' && !usesPhone
  // A phone picked here starts with its own file.
  const activeSaved = picksPhone ? phoneFile : imported && savedMicFor(micImport.library, imported)
  const shownChoice: 'native' | SavedMic =
    micChoice === null
      ? (activeSaved ?? 'native')
      : micChoice === 'native'
        ? 'native'
        : micChoice.saved

  const chooseInput = (device: MeasureInputDevice) => {
    setMicSource('device')
    if (micSource === 'device' && device.uid === inputUid) return
    setInputUid(device.uid)
    // The file belongs to the old mic; take the one that fits the new one.
    const file = calibrationFileFor(device, micImport.library)
    setMicChoice(file ? { saved: file } : 'native')
  }

  const choosePhone = () => {
    setMicSource('phone')
    // The pick for the wired mic does not fit the phone.
    if (micSource !== 'phone') setMicChoice(null)
  }

  const apply = async () => {
    if (micSource === 'device' && inputUid !== draft.setup.inputUid) engine.setInput(inputUid)
    engine.setSetup({
      micSource,
      outputPair,
      channelMode,
      timing,
      name,
      seat,
      ...(picksPhone ? { flatMicFor: undefined } : {}),
    })
    // A calibration file belongs to one mic, so another one starts without it.
    const inUse = currentMicFile(engine.getState().draft)
    // Also before an import, so the phone's own file does not replace the one picked here.
    if (micChoice === 'native' || (micChoice && micSource === 'phone')) {
      engine.setSetup({ flatMicFor: micKey(engine.getState().draft.setup) })
    }
    if (micChoice === 'native') {
      if (inUse) engine.setMic('native', draft.orientation)
      if (micSource === 'device') rememberMicForDevice(inputUid, null)
    } else if (micChoice) {
      const { saved } = micChoice
      const ok =
        (inUse && savedMicFor(micImport.library, inUse)?.id === saved.id) ||
        (await micImport.importText(saved.calibrationText, saved.fileName))
      if (!ok) {
        setError('That file could not be used as a microphone calibration.')
        return
      }
      if (micSource === 'device') rememberMicForDevice(inputUid, saved.id)
    }
    onClose()
  }

  return (
    <AccessibleDialog
      title="Change setup"
      description="Pick what Neutrafi uses for this measurement."
      onClose={onClose}
      testId="change-setup-sheet"
      widthClass="max-w-[680px]"
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button size="sm" onClick={() => void apply()} disabled={micImport.importing}>
            Done
          </Button>
        </>
      }
    >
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
            onClick={() => chooseInput(device)}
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
          onClick={choosePhone}
          disabled={phoneConflict !== null}
          className="nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left"
        >
          <span className="nf-radio mt-0.5" data-checked={micSource === 'phone'} aria-hidden="true">
            {micSource === 'phone' && <Check className="h-2.5 w-2.5" />}
          </span>
          <span className="min-w-0 flex-1">
            <span className="text-[12px] font-semibold">{phoneName ?? 'Your phone'}</span>
            <span className="mt-0.5 block font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
              {`Neutrafi Remote · ${(usesPhone ? imported : phoneFile) ? 'calibration file found' : 'uncalibrated phone'}`}
            </span>
            {phoneConflict && (
              <span className="mt-0.5 block text-[11px] text-[var(--nf-color-text-secondary)]">
                {phoneConflict}
              </span>
            )}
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
          onClick={() => micImport.openPicker((saved) => setMicChoice({ saved }))}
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
            disabled={measured}
          />
        </div>
        <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {channelMode === 'stereo'
            ? 'Each spot is swept on the left speaker, then the right. Both responses are stored and designed separately.'
            : 'One sweep plays on both speakers at once. They share one correction.'}
          {measured &&
            ' The channels are fixed once a spot is measured. Start over to change them.'}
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
    </AccessibleDialog>
  )
}
