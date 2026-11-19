import { Smartphone } from 'lucide-react'
import { Button } from '@/components/ui/button'

export interface PhoneMicHandoffProps {
  /** Set true by the phone-mic track once its transport is available. */
  enabled?: boolean
  /** Called when the user asks to continue measurement on their phone. */
  onRequest?: () => void
  note?: string
}

/**
 * Hand-off point for "Use phone as mic".
 *
 * This component is deliberately a stub: the phone transport, pairing and
 * capture ingestion live in a separate track's component. That track replaces
 * this element (or flips `enabled` and handles `onRequest`) without touching
 * the survey state machine. Until then the control stays visible and disabled
 * with an honest note, so the design is reviewable and no fake phone path ships.
 */
export function PhoneMicHandoff({
  enabled = false,
  onRequest,
  note = 'Phone microphone support lands in a later update. The desktop microphone is used now.',
}: PhoneMicHandoffProps) {
  return (
    <div
      className="flex flex-wrap items-center justify-between gap-2 rounded-field border border-dashed border-[var(--nf-color-border-default)] px-3 py-2"
      data-testid="phone-mic-handoff"
    >
      <div>
        <p className="text-[10px] font-medium">Use phone as mic</p>
        <p className="text-[9px] leading-4 text-[var(--nf-color-text-tertiary)]">{note}</p>
      </div>
      <Button
        variant="secondary"
        size="sm"
        disabled={!enabled}
        onClick={onRequest}
        title={enabled ? undefined : 'Not available in this build'}
      >
        <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
        Use phone as mic
      </Button>
    </div>
  )
}
