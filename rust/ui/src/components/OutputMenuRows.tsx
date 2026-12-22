import { Check } from 'lucide-react'
import { useState } from 'react'
import { useEqLibrary } from '@/hooks/useEqLibrary'
import { useOutputView } from '@/hooks/useOutputView'
import { correctionLabel, eqLabel } from '@/lib/outputView'
import type { ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

/**
 * The outputs in the menu of the top bar. Choosing a row shows that output in
 * the window; only "Listen here" changes where the sound plays.
 */
export function OutputMenuRows({
  profiles,
  onDone,
}: {
  profiles: ReadonlyArray<ProfileSummary>
  onDone: () => void
}) {
  const { outputs, shown, view, listen } = useOutputView()
  const library = useEqLibrary()
  const [error, setError] = useState<string | null>(null)

  const play = async (id: string) => {
    setError(null)
    try {
      await listen(id)
      onDone()
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught))
    }
  }

  return (
    <div role="group" aria-label="Outputs">
      <p className="nf-eyebrow px-2.5 pb-1.5 pt-1">Outputs</p>
      <div className="max-h-[38vh] overflow-y-auto">
        {outputs.map((output) => {
          const selected = output.id === shown?.id
          return (
            <div key={output.id} role="none" className="flex items-center gap-1 pr-1.5">
              <button
                type="button"
                role="menuitemradio"
                aria-checked={selected}
                onClick={() => {
                  view(output.id)
                  onDone()
                }}
                className={cn(
                  'nf-menu-item flex min-w-0 flex-1 items-start gap-2 px-2.5 py-2 text-left transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                  selected && 'bg-[var(--nf-color-action-ghost-bg-hover)]',
                )}
              >
                <span className="mt-0.5 flex h-3.5 w-3.5 shrink-0 items-center justify-center">
                  {selected && (
                    <Check className="h-3 w-3 text-[var(--nf-accent-ink)]" aria-hidden="true" />
                  )}
                </span>
                <span className="min-w-0">
                  <span className="block truncate text-[13px] font-medium">{output.name}</span>
                  <span className="block truncate text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                    {correctionLabel(output.sound, profiles)} · EQ{' '}
                    {eqLabel(output.sound, library.entries)}
                  </span>
                </span>
              </button>
              {output.playing || !output.connected ? (
                <span className="shrink-0 px-2 text-[11px] text-[var(--nf-color-text-secondary)]">
                  {output.playing ? 'Playing' : 'Not connected'}
                </span>
              ) : (
                <button
                  type="button"
                  role="menuitem"
                  aria-label={`Listen here: ${output.name}`}
                  onClick={() => void play(output.id)}
                  className="nf-control h-7 shrink-0 rounded-full px-2.5 text-[11.5px] font-medium"
                >
                  Listen here
                </button>
              )}
            </div>
          )
        })}
      </div>
      {error && (
        <p
          role="alert"
          className="px-2.5 py-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-danger)]"
        >
          {error}
        </p>
      )}
      <div className="-mx-1.5 my-1.5 h-px bg-[var(--nf-color-border-subtle)]" />
    </div>
  )
}
