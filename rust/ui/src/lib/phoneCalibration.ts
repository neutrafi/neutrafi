import type { SurveyDraft, SurveyPoint } from '@/lib/survey'
import type { RemoteDevice } from '@/types'
import { isPhoneCalibration, type MicLibrary, type SavedMic } from './micLibrary'
import { capturePosition } from './roomApi'

/** Take pairs recorded before the file is made (the command accepts 2 to 8). */
export const PHONE_CALIBRATION_TAKES = 3

/** Which phone a calibration belongs to: its id among the paired ones, and its name. */
type Phone = Pick<RemoteDevice, 'id' | 'label'>

/**
 * The newest saved calibration that can belong to `phone`; only its `own` one
 * is used without asking. Every iPhone has the name "iPhone", and a phone that
 * pairs again gets a new id. So the name alone decides only while no other
 * paired phone has it and all files with it were made with one phone.
 */
export function phoneCalibrationFor(
  library: MicLibrary,
  phone: Phone,
  paired: Phone[],
): { file: SavedMic; own: boolean } | null {
  const files = library.mics.filter((mic) => isPhoneCalibration(mic.calibrationText)).reverse()
  const made = files.find((mic) => mic.phoneId === phone.id)
  if (made) return { file: made, own: true }
  const named = files.filter((mic) => mic.model === phone.label)
  if (named.length === 0) return null
  const own =
    named.every((mic) => mic.phoneId === named[0].phoneId) &&
    paired.every((other) => other.id === phone.id || other.label !== phone.label)
  return { file: named[0], own }
}

/**
 * One take from the left speaker, by the wired reference mic or by the phone.
 * Returns the stored capture handle.
 */
export async function recordCalibrationTake(
  draft: SurveyDraft,
  which: 'reference' | 'phone',
  take: number,
  referenceUid: string,
): Promise<string> {
  const point: SurveyPoint = {
    id: `phone-cal-${which}-${take}`,
    label: `C${take}`,
    x: 0,
    y: 0,
    captured: false,
    skipped: false,
    active: true,
    note: `Phone calibration ${which} take ${take}`,
  }
  const takeDraft: SurveyDraft = {
    ...draft,
    setup: {
      ...draft.setup,
      micSource: which === 'phone' ? 'phone' : 'device',
      inputUid: which === 'reference' ? referenceUid : draft.setup.inputUid,
    },
  }
  const outcome = await capturePosition(takeDraft, point, 'left')
  if (!outcome.capture) throw new Error('The take was not stored.')
  return outcome.capture.handle
}
