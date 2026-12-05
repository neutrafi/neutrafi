import { Volume2, VolumeX } from 'lucide-react'

/** Says plainly whether the Check override is heard right now. */
export function CheckLiveNote({ live, active }: { live: boolean; active: boolean }) {
  return (
    <p
      role="status"
      className="nf-note mt-3"
      data-tone={!live ? 'warning' : active ? 'live' : undefined}
      data-testid="check-live-note"
    >
      {live ? <Volume2 aria-hidden="true" /> : <VolumeX aria-hidden="true" />}
      {!live
        ? 'System audio is not running through Neutrafi, so checks are not heard. Start it from Home.'
        : active
          ? 'Check active · you are hearing the override'
          : 'Plain path · no check active'}
    </p>
  )
}
