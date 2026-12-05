import { ArrowRight, Headphones, SlidersHorizontal } from 'lucide-react'
import { Button } from '@/components/ui/button'

/** S-CHK-OVERVIEW — listening checks never change the saved profile. */
export function CheckOverview({
  onTranslation,
  onCompare,
}: {
  onTranslation: () => void
  onCompare: () => void
}) {
  return (
    <div className="nf-page">
      <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Check</h1>
      <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        Audition the mix through other playback systems, then compare mono, solo, reference level
        and Correction compare. Checks are temporary and never change the saved profile.
      </p>

      <div className="mt-5 grid gap-4 lg:grid-cols-2">
        <section className="nf-card flex flex-col p-5" aria-labelledby="check-translation-title">
          <span className="flex h-8 w-8 items-center justify-center rounded-field bg-[var(--nf-color-surface-sunken)] text-[var(--accent)]">
            <Headphones className="h-4 w-4" aria-hidden="true" />
          </span>
          <h2 id="check-translation-title" className="mt-3 text-[17px] font-semibold">
            Translation Check
          </h2>
          <p className="mt-1 flex-1 text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
            Hear your mix on laptop, phone, earbuds, car, club and TV. Levels are matched without
            boosting past +6 dB; built-ins are original parametric approximations, not vendor curves.
          </p>
          <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Up to 4 devices at once · Built-in model / Your file
          </p>
          <Button className="mt-3 self-start" size="sm" onClick={onTranslation}>
            Open Translation Check
            <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </section>

        <section className="nf-card flex flex-col p-5" aria-labelledby="check-compare-title">
          <span className="flex h-8 w-8 items-center justify-center rounded-field bg-[var(--nf-color-surface-sunken)] text-[var(--accent)]">
            <SlidersHorizontal className="h-4 w-4" aria-hidden="true" />
          </span>
          <h2 id="check-compare-title" className="mt-3 text-[17px] font-semibold">
            Compare
          </h2>
          <p className="mt-1 flex-1 text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
            Reference level, mono, L/R solo and gain-matched Correction before and after. Everything here is
            temporary and reverts when you leave the screen.
          </p>
          <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Solo is not a balance change · notes are saved locally
          </p>
          <Button className="mt-3 self-start" size="sm" variant="secondary" onClick={onCompare}>
            Open Compare
            <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </section>
      </div>

      <p className="mt-4 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
        Checks change what you hear while system audio runs through Neutrafi. They play after your
        tone and before the safety clip, and end when you leave the screen or stop processing.
        Translation works best with correction on, but still runs when it is off.
      </p>
    </div>
  )
}
