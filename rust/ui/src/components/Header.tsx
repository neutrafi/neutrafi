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
    <header className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
      <div>
        <h1 className="text-[28px] font-semibold leading-none tracking-[-0.035em]">Neutrafi</h1>
        <p className="mt-1 text-xs text-muted-foreground">Global equalizer</p>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <div
          className="mr-1 inline-flex items-center gap-2 text-[11px] text-muted-foreground"
          data-testid="audio-status"
        >
          <span
            className={cn(
              'h-1.5 w-1.5 rounded-full bg-muted-foreground',
              audio.running && 'bg-emerald-400',
            )}
            aria-hidden="true"
          />
          <span>{audio.running ? `Live · ${rate}` : 'Preview'}</span>
        </div>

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

        <div className="flex items-center gap-2 pl-1">
          <Switch
            id="eq-enabled"
            checked={enabled}
            onCheckedChange={onToggleEnabled}
            aria-label="EQ on"
          />
          <Label htmlFor="eq-enabled" className="text-xs font-normal text-muted-foreground">
            EQ on
          </Label>
        </div>

        <Button variant="ghost" size="sm" onClick={onReset} disabled={busy}>
          <RotateCcw className="h-3 w-3" aria-hidden="true" />
          Reset
        </Button>
      </div>
    </header>
  )
}
