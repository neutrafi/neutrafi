import { useEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { guessSetup } from '@/lib/deviceHints'
import {
  addMic,
  isPhoneCalibration,
  loadMicLibrary,
  setDefaultMic,
  type MicLibrary,
} from '@/lib/micLibrary'
import {
  PHONE_CALIBRATION_TAKES,
  phoneCalibrationFor,
  recordCalibrationTake,
} from '@/lib/phoneCalibration'
import { roomPhoneTransfer, type PhoneTransferResult } from '@/lib/roomApi'
import type { SurveyState } from '@/lib/survey'
import { Hint, Panel } from './shared'

interface Take {
  reference: string
  phone: string | null
}

/**
 * Calibrate the phone against the wired measurement mic: take pairs at one
 * spot, then a calibration file saved under the phone's name and used for
 * this survey. A saved file for the same phone is used without asking.
 */
export function PhoneCalibrationPanel({
  state,
  phoneName,
  library,
  importText,
  onUnsavedChange,
}: {
  state: SurveyState
  phoneName: string | null
  library: MicLibrary
  importText: (text: string, fileName: string) => Promise<boolean>
  onUnsavedChange?: (unsaved: boolean) => void
}) {
  const [takes, setTakes] = useState<Take[]>([])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<PhoneTransferResult | null>(null)
  const [open, setOpen] = useState(false)
  const autoUsed = useRef(false)

  const saved = phoneName ? phoneCalibrationFor(library, phoneName) : null
  const usingFile = state.draft.micId === 'imported' && state.draft.importedMic !== null
  // shortcut: the reference is the best wired mic guessSetup finds; add a picker if people ask.
  const reference = guessSetup(state.inputs, library)
  const referenceInput = reference.input
  const referenceText =
    reference.savedMic && !isPhoneCalibration(reference.savedMic.calibrationText)
      ? reference.savedMic.calibrationText
      : null
  const paired = state.phone === 'paired'
  const done = takes.filter((take) => take.phone !== null).length
  const nextIsPhone = takes.length > 0 && takes[takes.length - 1].phone === null

  // Takes live only in this panel: leaving Setup would drop them, so the survey asks first.
  useEffect(() => {
    onUnsavedChange?.(takes.length > 0)
  }, [takes.length, onUnsavedChange])
  useEffect(() => () => onUnsavedChange?.(false), [onUnsavedChange])
  useEffect(() => {
    if (autoUsed.current || !saved || state.draft.micId !== 'native') return
    autoUsed.current = true
    void importText(saved.calibrationText, saved.fileName)
  }, [importText, saved, state.draft.micId])

  const record = async () => {
    if (!referenceInput) return
    setBusy(true)
    setError(null)
    try {
      if (nextIsPhone) {
        const handle = await recordCalibrationTake(
          state.draft,
          'phone',
          takes.length,
          referenceInput.uid,
        )
        setTakes((current) =>
          current.map((take, index) =>
            index === current.length - 1 ? { ...take, phone: handle } : take,
          ),
        )
      } else {
        const handle = await recordCalibrationTake(
          state.draft,
          'reference',
          takes.length + 1,
          referenceInput.uid,
        )
        setTakes((current) => [...current, { reference: handle, phone: null }])
      }
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught))
    } finally {
      setBusy(false)
    }
  }

  const make = async () => {
    if (!phoneName) return
    setBusy(true)
    setError(null)
    try {
      const complete = takes.filter((take) => take.phone !== null)
      setResult(
        await roomPhoneTransfer({
          surveyId: state.draft.id,
          referenceHandles: complete.map((take) => take.reference),
          phoneHandles: complete.map((take) => take.phone as string),
          referenceMicText: referenceText,
          phoneName,
        }),
      )
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught))
    } finally {
      setBusy(false)
    }
  }

  const save = async () => {
    if (!result || !phoneName) return
    const fileName = `${phoneName} calibration.txt`
    const first = result.points[0]
    const last = result.points[result.points.length - 1]
    // Saving makes a file the library default; a phone file must not become the wired default.
    const before = loadMicLibrary().defaultId
    addMic({
      model: phoneName,
      serial: null,
      orientation: null,
      sensitivityDb: null,
      points: result.points.length,
      range: first && last ? `${Math.round(first.hz)}–${Math.round(last.hz)} Hz` : '—',
      fileName,
      calibrationText: result.fileText,
    })
    // Restore even an absent default: the phone file must not become the wired default.
    setDefaultMic(before)
    if (await importText(result.fileText, fileName)) {
      setTakes([])
      setResult(null)
      setOpen(false)
    }
  }

  const restart = () => {
    setTakes([])
    setResult(null)
    setError(null)
  }

  if (usingFile && !open) {
    return (
      <Panel title="Phone calibration">
        <Hint>This phone uses its saved calibration, so correction can cover the full range.</Hint>
        <Button
          variant="secondary"
          size="sm"
          className="mt-2"
          onClick={() => setOpen(true)}
          data-testid="phone-cal-again"
        >
          Calibrate again
        </Button>
      </Panel>
    )
  }

  return (
    <Panel title="Calibrate this phone" right={`${done} of ${PHONE_CALIBRATION_TAKES} recordings`}>
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        A measurement mic on this computer can calibrate the phone, so correction covers the full
        range. Put the mic&apos;s capsule at the listening spot and record. Then hold the
        phone&apos;s microphone where the capsule was and record again. Repeat{' '}
        {PHONE_CALIBRATION_TAKES} times.
      </p>
      {!referenceInput ? (
        <Hint warn>Connect a measurement mic to this computer to calibrate the phone.</Hint>
      ) : !paired ? (
        <Hint>Pair the phone first. The pairing sheet opens when you continue.</Hint>
      ) : result ? (
        <div className="mt-2" data-testid="phone-cal-result">
          <p className="font-mono text-[11px] leading-4">
            Recordings agree within {result.spreadDb.toFixed(1)} dB · Repeat check: the wired mic
            agrees within {result.repeatDb.toFixed(1)} dB
          </p>
          <div className="mt-2 flex flex-wrap gap-2">
            <Button
              size="sm"
              onClick={() => void save()}
              disabled={busy}
              data-testid="phone-cal-save"
            >
              Save and use
            </Button>
            <Button variant="ghost" size="sm" onClick={restart} disabled={busy}>
              Start over
            </Button>
          </div>
        </div>
      ) : (
        <div className="mt-2 flex flex-wrap gap-2">
          {done < PHONE_CALIBRATION_TAKES || nextIsPhone ? (
            <Button
              size="sm"
              onClick={() => void record()}
              disabled={busy}
              data-testid="phone-cal-record"
            >
              {nextIsPhone ? 'Record with the phone' : `Record with ${referenceInput.name}`}
            </Button>
          ) : (
            <Button
              size="sm"
              onClick={() => void make()}
              disabled={busy || !phoneName}
              data-testid="phone-cal-make"
            >
              Make the calibration
            </Button>
          )}
          {takes.length > 0 && (
            <Button variant="ghost" size="sm" onClick={restart} disabled={busy}>
              Start over
            </Button>
          )}
        </div>
      )}
      {referenceInput && !referenceText && (
        <Hint>
          No calibration file for {referenceInput.name}, so the result assumes it is flat.
        </Hint>
      )}
      {!phoneName && done >= PHONE_CALIBRATION_TAKES && !nextIsPhone && !result && (
        <Hint>Pair the phone so its calibration can be saved under its name.</Hint>
      )}
      {error && (
        <Hint warn>
          <span role="alert">{error}</span>
        </Hint>
      )}
    </Panel>
  )
}
