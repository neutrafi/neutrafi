import { Volume2, VolumeX } from 'lucide-react'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useOutputView } from '@/hooks/useOutputView'
import { LIVE_CORRECTION_UNAVAILABLE } from '@/lib/hostApi'

/** Says plainly whether the Check override is heard right now, and where. */
export function CheckLiveNote({ live, active }: { live: boolean; active: boolean }) {
  const perms = useHostPermissions()
  const canRun = perms?.liveCorrection !== false
  const view = useOutputView()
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
          : `${LIVE_CORRECTION_UNAVAILABLE} Checks are not heard.`
        : active
          ? 'Check active · you are hearing the override'
          : 'No check active'}
      {live && !view.live && view.playing && ` · Checks are for ${view.playing.name}, which plays`}
    </p>
  )
}
