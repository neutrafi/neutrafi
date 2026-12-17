import { Volume2, VolumeX } from 'lucide-react'
import { useHostPermissions } from '@/hooks/useHostPermissions'

/** Says plainly whether the Check override is heard right now. */
export function CheckLiveNote({ live, active }: { live: boolean; active: boolean }) {
  const perms = useHostPermissions()
  const canRun = perms?.liveCorrection !== false
  return (
    <p
      role="status"
      className="nf-note mt-3"
      data-tone={!live ? 'warning' : active ? 'live' : undefined}
      data-testid="check-live-note"
    >
      {live ? <Volume2 aria-hidden="true" /> : <VolumeX aria-hidden="true" />}
      {!live
        ? canRun
          ? 'System audio is not running through Neutrafi, so checks are not heard. Start it from Home.'
          : 'Correction cannot run on this system yet, so checks are not heard.'
        : active
          ? 'Check active · you are hearing the override'
          : 'Plain path · no check active'}
    </p>
  )
}
