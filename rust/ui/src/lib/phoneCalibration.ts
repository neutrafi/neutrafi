import type { SurveyDraft, SurveyPoint } from '@/lib/survey'
import type { MicLibrary, SavedMic } from './micLibrary'
import { capturePosition } from './roomApi'

/** First line of every file `room_phone_transfer` writes. */
export const PHONE_FILE_HEADER = '* Neutrafi phone mic calibration'

/** Take pairs recorded before the file is made (the command accepts 2 to 8). */
export const PHONE_CALIBRATION_TAKES = 3

export function isPhoneCalibration(text: string): boolean {
  return text.startsWith(PHONE_FILE_HEADER)
}

/** The newest saved calibration for this phone, by the name it paired with. */
export function phoneCalibrationFor(library: MicLibrary, phoneName: string): SavedMic | null {
  return (
    [...library.mics]
      .reverse()
      .find((mic) => isPhoneCalibration(mic.calibrationText) && mic.model === phoneName) ?? null
  )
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
