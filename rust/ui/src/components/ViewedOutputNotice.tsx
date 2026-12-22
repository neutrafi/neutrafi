import { Eye } from 'lucide-react'
import { useOutputView } from '@/hooks/useOutputView'

/** Says that the window shows an output that is not the one you hear. */
export function ViewedOutputNotice() {
  const { live, shown, playing, view } = useOutputView()
  if (live || !shown) return null
  return (
    <p role="status" className="nf-note mx-5 mt-3 items-center" data-testid="viewed-output-notice">
      <Eye aria-hidden="true" />
      <span className="min-w-0 flex-1">
        <strong className="font-semibold text-foreground">You are editing {shown.name}.</strong>{' '}
        {playing ? `Sound plays on ${playing.name}.` : 'No output plays now.'}
      </span>
      <button
        type="button"
        onClick={() => view(null)}
        className="shrink-0 font-semibold text-foreground hover:underline"
      >
        {playing ? `Back to ${playing.name}` : 'Back'}
      </button>
    </p>
  )
}
