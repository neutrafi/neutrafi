import { PairingSheet, type PairingSheetProps } from '@/components/remote/PairingSheet'

/** Calibrate's "Continue on phone": the shared pairing sheet in survey mode. */
export function PhoneHandoff(props: Omit<PairingSheetProps, 'variant'>) {
  return <PairingSheet variant="survey" {...props} />
}
