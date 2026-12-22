import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Textarea } from '@/components/ui/textarea'

interface ApoPanelProps {
  onApply: (text: string) => Promise<void>
  onExport: () => Promise<string>
}

export function ApoPanel({ onApply, onExport }: ApoPanelProps) {
  const [text, setText] = useState('')
  const [working, setWorking] = useState(false)

  const apply = async () => {
    if (!text.trim() || working) return
    setWorking(true)
    try {
      await onApply(text)
    } catch {
      // The hook surfaces the error toast.
    } finally {
      setWorking(false)
    }
  }

  const exportConfig = async () => {
    if (working) return
    setWorking(true)
    try {
      const exported = await onExport()
      if (exported) setText(exported)
    } finally {
      setWorking(false)
    }
  }

  return (
    <section className="flex flex-1 flex-col">
      <div className="flex items-baseline justify-between gap-3">
        <h3 className="text-[13px] font-semibold">APO config</h3>
      </div>

      <Textarea
        aria-label="Equalizer APO configuration"
        spellCheck={false}
        value={text}
        placeholder={
          'Preamp: -3 dB\nFilter: ON LS Fc 105 Hz Gain 3 dB Q 0.7\nFilter: ON PK Fc 1000 Hz Gain -2 dB Q 1.0'
        }
        onChange={(event) => setText(event.target.value)}
        className="mt-3 min-h-[180px] flex-1 resize-y rounded-panel bg-[var(--nf-color-surface-sunken)] font-[family-name:var(--nf-font-code)] text-[12px] leading-5 text-foreground shadow-[var(--nf-inset-recess)]"
      />

      <div className="mt-3 flex gap-2">
        <Button
          size="sm"
          onClick={apply}
          disabled={working || !text.trim()}
          title={text.trim() ? undefined : 'Enter a configuration first.'}
        >
          Apply APO
        </Button>
        <Button variant="secondary" size="sm" onClick={exportConfig} disabled={working}>
          Export
        </Button>
      </div>

      <p className="mt-2 text-[11px] leading-4 text-muted-foreground">
        Preamp, GraphicEQ and Filter PK/LS/HS/LP/HP/NO/BP/AP. Convolution, VST and Include are
        rejected.
      </p>
    </section>
  )
}
