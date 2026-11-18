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
    <section className="flex flex-1 flex-col p-6">
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[13px] font-medium tracking-[-0.01em]">APO config</h2>
      </div>

      <Textarea
        aria-label="Equalizer APO configuration"
        spellCheck={false}
        value={text}
        placeholder={
          'Preamp: -3 dB\nGraphicEQ: 31 0; 62 0; 125 0; ...\nFilter: ON PK Fc 1000 Hz Gain -2 dB Q 1.0'
        }
        onChange={(event) => setText(event.target.value)}
        className="mt-4 min-h-[132px] flex-1 resize-y bg-[var(--nf-color-surface-sunken)] font-mono text-[10px] leading-relaxed text-foreground"
      />

      <div className="mt-2 flex gap-2">
        <Button variant="outline" size="sm" onClick={apply} disabled={working || !text.trim()}>
          Apply APO
        </Button>
        <Button variant="ghost" size="sm" onClick={exportConfig} disabled={working}>
          Export
        </Button>
      </div>

      <p className="mt-2 text-[10px] leading-relaxed text-muted-foreground">
        Preamp, GraphicEQ and Filter PK/LS/HS/LP/HP/NO/BP/AP. Convolution, VST and Include are
        rejected.
      </p>
    </section>
  )
}
