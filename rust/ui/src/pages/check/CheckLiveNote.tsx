import { Volume2 } from 'lucide-react'

/** Says plainly whether the Check override is heard right now. */
export function CheckLiveNote({ live, active }: { live: boolean; active: boolean }) {
  return (
    <p
      role="status"
      className="mt-3 flex items-center gap-1.5 rounded-field bg-[var(--nf-color-feedback-neutral-surface)] px-2.5 py-2 font-mono text-[10px] text-[var(--nf-color-feedback-neutral)]"
      data-testid="check-live-note"
    >
      <Volume2 className="h-3 w-3" aria-hidden="true" />
      {!live
        ? 'System audio is not running through Neutrafi, so checks are not heard. Start it from Home.'
        : active
          ? 'Check active · you are hearing the override'
          : 'Plain path · no check active'}
    </p>
  )
}
