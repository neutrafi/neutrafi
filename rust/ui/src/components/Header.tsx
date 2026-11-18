import { RotateCcw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { cn } from '@/lib/utils'
import type { AudioStatus } from '@/types'

interface HeaderProps {
  audio: AudioStatus
  enabled: boolean
  busy: boolean
  onToggleEnabled: (enabled: boolean) => void
  onToggleAudio: () => void
  onApplyLive: () => void
  onReset: () => void
}

export function Header({
  audio,
  enabled,
  busy,
  onToggleEnabled,
  onToggleAudio,
  onApplyLive,
  onReset,
}: HeaderProps) {
  const rate = audio.sampleRate > 0 ? `${(audio.sampleRate / 1000).toFixed(1)} kHz` : ''

  return (
    <header className="flex flex-wrap items-center justify-between gap-3 rounded-card border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-raised)] px-4 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <div
          className="inline-flex items-center gap-2 font-mono text-[10px] text-[var(--nf-color-text-secondary)]"
          data-testid="audio-status"
        >
          <span
            className={cn(
              'h-1.5 w-1.5 rounded-full bg-[var(--nf-color-text-tertiary)]',
              audio.running && 'bg-[var(--nf-color-feedback-live)]',
            )}
            aria-hidden="true"
          />
          <span>{audio.running ? `Live · ${rate}` : 'Preview'}</span>
        </div>

        <span
          className="hidden h-4 w-px bg-[var(--nf-color-border-subtle)] sm:block"
          aria-hidden="true"
        />

        <div className="flex items-center gap-2">
          <Switch
            id="eq-enabled"
            checked={enabled}
            onCheckedChange={onToggleEnabled}
            aria-label="EQ on"
          />
          <Label
            htmlFor="eq-enabled"
            className="text-[11px] font-normal text-[var(--nf-color-text-secondary)]"
          >
            Processing
          </Label>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant={audio.running ? 'outline' : 'default'}
          size="sm"
          data-testid="audio-toggle"
          disabled={busy}
          onClick={onToggleAudio}
        >
          {audio.running ? 'Stop system audio' : 'Start system audio'}
        </Button>

        {audio.running && (
          <Button variant="outline" size="sm" onClick={onApplyLive} disabled={busy}>
            Apply live
          </Button>
        )}

        <Button variant="ghost" size="sm" onClick={onReset} disabled={busy}>
          <RotateCcw className="h-3 w-3" aria-hidden="true" />
          Reset
        </Button>
      </div>
    </header>
  )
}
