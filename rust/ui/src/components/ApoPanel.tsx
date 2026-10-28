import { useState } from 'react'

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
      // The hook already surfaces the error toast.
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
    <section className="card">
      <div className="card-head">
        <h2>Equalizer APO</h2>
        <span className="meta">import / export</span>
      </div>
      <textarea
        aria-label="Equalizer APO configuration"
        spellCheck={false}
        value={text}
        placeholder={
          'Preamp: -3 dB\nGraphicEQ: 31 0; 62 0; 125 0; ...\nFilter: ON PK Fc 1000 Hz Gain -2 dB Q 1.0'
        }
        onChange={(event) => setText(event.target.value)}
      />
      <div className="apo-actions">
        <button className="btn primary" onClick={apply} disabled={working || !text.trim()}>
          Apply APO
        </button>
        <button className="btn" onClick={exportConfig} disabled={working}>
          Export
        </button>
      </div>
      <div className="note">
        Supported: <code>Preamp</code>, <code>GraphicEQ</code>, <code>Filter</code>{' '}
        PK/LS/HS/LP/HP/NO/BP/AP, <code>Channel</code>. Convolution/VST/Include are rejected.
      </div>
    </section>
  )
}
