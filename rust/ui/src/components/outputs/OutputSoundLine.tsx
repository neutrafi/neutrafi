import { useState } from 'react'
import { MenuButton } from '@/components/eq/MenuButton'
import { ForgetOutput } from '@/components/outputs/ForgetOutput'
import { Button } from '@/components/ui/button'
import type { useEqLibrary } from '@/hooks/useEqLibrary'
import { useOutputView } from '@/hooks/useOutputView'
import { unsavedDraft } from '@/lib/eqLibrary'
import { correctionLabel, eqLabel, targetLabel, type OutputEntry } from '@/lib/outputView'
import { copyOutputSound } from '@/lib/soundsApi'
import { navigateTo } from '@/onboarding/navigation'
import type { ProfileSummary } from '@/types'

/** Correction, Target and EQ of one output, with the ways to change them. */
export function OutputSoundLine({
  id,
  profiles,
  library,
  onNotice,
}: {
  id: string
  profiles: ReadonlyArray<ProfileSummary>
  library: Pick<ReturnType<typeof useEqLibrary>, 'entries' | 'save'>
  onNotice: (message: string) => void
}) {
  const { outputs, view, adopt } = useOutputView()
  const [busy, setBusy] = useState(false)
  const output = outputs.find((entry) => entry.id === id)
  if (!output) return null
  const { sound } = output

  const copyFrom = async (source: OutputEntry) => {
    setBusy(true)
    try {
      const selected = library.entries.find((entry) => entry.id === sound.eqEntry) ?? null
      const draft = unsavedDraft(selected, sound.eq, library.entries)
      const kept = draft && (await library.save(draft))
      adopt(await copyOutputSound(source.id, output.id))
      onNotice(
        `${output.name} now has the target and EQ of ${source.name}.` +
          (kept ? ` Its old EQ is saved as ${kept.name}.` : ''),
      )
    } catch (error) {
      onNotice(
        `Could not copy from ${source.name}: ${error instanceof Error ? error.message : String(error)}`,
      )
    } finally {
      setBusy(false)
    }
  }

  const layers = [
    ['Correction', correctionLabel(sound, profiles)],
    ['Target', targetLabel(sound, profiles)],
    ['EQ', eqLabel(sound, library.entries)],
  ]
  const others = outputs.filter((entry) => entry.id !== id)
  return (
    <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1.5">
      <dl
        aria-label={`Sound of ${output.name}`}
        className="flex min-w-0 flex-wrap gap-x-4 gap-y-0.5 text-[12px] leading-5"
      >
        {layers.map(([layer, value]) => (
          <div key={layer} className="flex min-w-0 gap-1.5">
            <dt className="text-[var(--nf-color-text-tertiary)]">{layer}</dt>
            <dd className="max-w-[200px] truncate font-medium" title={value}>
              {value}
            </dd>
          </div>
        ))}
      </dl>
      <div className="flex items-center gap-1.5">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          aria-label={`Edit sound of ${output.name}`}
          onClick={() => {
            view(output.id)
            navigateTo('sound')
          }}
        >
          Edit sound
        </Button>
        {others.length > 0 && (
          <MenuButton
            label={`Copy from another output: target and EQ for ${output.name}`}
            align="left"
            variant="ghost"
            disabled={busy}
            items={others.map((source) => ({
              label: source.name,
              onSelect: () => void copyFrom(source),
            }))}
          >
            Copy from…
          </MenuButton>
        )}
        <ForgetOutput output={output} entries={library.entries} onNotice={onNotice} />
      </div>
    </div>
  )
}
