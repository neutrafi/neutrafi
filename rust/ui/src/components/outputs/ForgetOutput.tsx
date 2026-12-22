import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { useOutputView } from '@/hooks/useOutputView'
import { unsavedDraft } from '@/lib/eqLibrary'
import { isNewSound, type OutputEntry } from '@/lib/outputView'
import { forgetOutputSound } from '@/lib/soundsApi'
import type { EqLibraryEntry } from '@/types'

/** Removes what was set for an output, after asking. Nothing for an output with nothing set. */
export function ForgetOutput({
  output,
  entries,
  onNotice,
}: {
  output: OutputEntry
  entries: EqLibraryEntry[]
  onNotice: (message: string) => void
}) {
  const { viewed, view, adopt } = useOutputView()
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const { id, name, sound } = output
  if (isNewSound(sound)) return null

  const selected = entries.find((entry) => entry.id === sound.eqEntry) ?? null
  const unsaved = unsavedDraft(selected, sound.eq, entries) !== null

  const forget = async () => {
    setBusy(true)
    try {
      const sounds = await forgetOutputSound(id)
      // It is in no list any more, so the window cannot stay on it.
      if (viewed === id && !output.connected) view(null)
      onNotice(`${name} is forgotten. It plays with a flat sound, like a new output.`)
      adopt(sounds)
    } catch (error) {
      onNotice(
        `Could not forget ${name}: ${error instanceof Error ? error.message : String(error)}`,
      )
    } finally {
      setBusy(false)
      setAsking(false)
    }
  }

  return (
    <>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-label={`Forget this output: ${name}`}
        onClick={() => setAsking(true)}
      >
        Forget this output
      </Button>
      {asking && (
        <AccessibleDialog
          title={`Forget ${name}?`}
          description="This removes its Correction, Target and EQ. After that it plays like a new output: no correction, a flat target and a flat EQ."
          onClose={() => setAsking(false)}
          testId="forget-output-dialog"
          closeLabel="Close forget output"
          widthClass="max-w-[460px]"
          footer={
            <>
              <Button
                type="button"
                variant="secondary"
                data-autofocus
                onClick={() => setAsking(false)}
              >
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={busy}
                onClick={() => void forget()}
              >
                {busy ? 'Forgetting…' : 'Forget this output'}
              </Button>
            </>
          }
        >
          <ul className="flex list-disc flex-col gap-1 pl-4 text-[12.5px] leading-5">
            {output.playing && (
              <li>It plays now, so you hear the change at once. It can get louder.</li>
            )}
            {unsaved && <li>Its EQ is not saved in your library and will be lost.</li>}
            <li>
              Your saved Profiles and EQs stay
              {output.kind === 'group' ? ', and so do the group and its outputs.' : '.'}
            </li>
          </ul>
        </AccessibleDialog>
      )}
    </>
  )
}
