import { Panel, type StepProps } from './shared'
import { useState } from 'react'
import { Volume2 } from 'lucide-react'
import { Button } from '@/components/ui/button'

/* ------------------------------------------------------------------ */
/* Listen — hold to bypass before applying                             */
/* ------------------------------------------------------------------ */

export function ListenStep({ state }: StepProps) {
  const [preview, setPreview] = useState(false)
  const design = state.design
  return (
    <Panel title="Hear the difference" right="preview only, not saved">
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        Play some music you know well. Hold the button to hear it without the correction.
      </p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <Button
          variant="secondary"
          size="sm"
          onPointerDown={() => setPreview(true)}
          onPointerUp={() => setPreview(false)}
          onPointerLeave={() => setPreview(false)}
          onKeyDown={(event) => {
            if (event.key === ' ' || event.key === 'Enter') setPreview(true)
          }}
          onKeyUp={() => setPreview(false)}
          disabled={!design}
          aria-pressed={preview}
        >
          <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
          Hold to bypass
        </Button>
        {preview && (
          <span className="nf-badge !h-5 !px-2 !text-[10.5px]" data-tone="measuring">
            Bypassed
          </span>
        )}
      </div>
      {!design && (
        <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
          Design the correction in the strength step first.
        </p>
      )}
    </Panel>
  )
}
