import { Check, ChevronDown } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ProfileManagerSheet } from '@/components/ProfileManagerSheet'
import { FALLBACK_PROFILE_SUMMARIES } from '@/lib/profiles'
import type { ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

interface ProfileChipProps {
  activeId: string
  profiles?: ReadonlyArray<ProfileSummary>
  onSelect: (profile: ProfileSummary) => void
  className?: string
  compact?: boolean
}

export function ProfileChip({
  activeId,
  profiles,
  onSelect,
  className,
  compact = false,
}: ProfileChipProps) {
  const [open, setOpen] = useState(false)
  const [managing, setManaging] = useState(false)
  const rootRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const menuId = useId()
  const list = profiles && profiles.length > 0 ? profiles : FALLBACK_PROFILE_SUMMARIES
  const active = list.find((profile) => profile.id === activeId) ?? list[0]

  useEffect(() => {
    if (!open) return
    const handlePointer = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false)
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setOpen(false)
        buttonRef.current?.focus()
      }
    }
    window.addEventListener('pointerdown', handlePointer)
    window.addEventListener('keydown', handleKey)
    return () => {
      window.removeEventListener('pointerdown', handlePointer)
      window.removeEventListener('keydown', handleKey)
    }
  }, [open])

  return (
    <div className={cn('relative', className)} ref={rootRef}>
      <button
        ref={buttonRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((value) => !value)}
        className={cn(
          'inline-flex items-center gap-2 rounded-full border border-[var(--nf-profilechip-border)] bg-[var(--nf-profilechip-bg)] text-left transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
          compact ? 'h-7 max-w-[220px] px-2.5' : 'h-8 max-w-[280px] px-3',
        )}
        data-testid="profile-chip"
      >
        <span
          className={cn(
            'h-1.5 w-1.5 shrink-0 rounded-full',
            active.kind === 'flat' ? 'bg-[var(--nf-color-text-tertiary)]' : 'bg-[var(--accent)]',
          )}
          aria-hidden="true"
        />
        <span className="min-w-0 truncate text-[12px] font-medium text-foreground">
          {active.name}
        </span>
        <ChevronDown
          className={cn(
            'h-3 w-3 shrink-0 text-[var(--nf-color-text-tertiary)]',
            open && 'rotate-180',
          )}
          aria-hidden="true"
        />
      </button>

      {open && (
        <div
          id={menuId}
          role="menu"
          aria-label="Profiles"
          className="absolute right-0 z-50 mt-1.5 w-[286px] rounded-control border border-[var(--nf-color-border-strong)] bg-popover p-1 shadow-overlay animate-nf-rise-in"
        >
          <p className="nf-eyebrow px-2.5 pb-1 pt-1.5">Profiles</p>
          {list.map((profile) => {
            const selected = profile.id === active.id
            return (
              <button
                key={profile.id}
                type="button"
                role="menuitemradio"
                aria-checked={selected}
                onClick={() => {
                  onSelect(profile)
                  setOpen(false)
                  buttonRef.current?.focus()
                }}
                className={cn(
                  'flex w-full items-start gap-2 rounded-chip px-2 py-1.5 text-left transition-colors',
                  selected
                    ? 'bg-[var(--nf-color-selection-bg)] text-[var(--nf-color-selection-fg)]'
                    : 'hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                )}
              >
                <span className="mt-0.5 flex h-3.5 w-3.5 shrink-0 items-center justify-center">
                  {selected && (
                    <Check
                      className="h-3 w-3 text-[var(--nf-color-feedback-live)]"
                      aria-hidden="true"
                    />
                  )}
                </span>
                <span className="min-w-0">
                  <span className="block truncate text-[12px] font-medium">{profile.name}</span>
                  <span className="block font-mono text-[10px] leading-4 opacity-70">
                    {profile.meta}
                  </span>
                </span>
              </button>
            )
          })}
          <div className="my-1 h-px bg-[var(--nf-color-border-subtle)]" />
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setOpen(false)
              setManaging(true)
            }}
            className="w-full rounded-chip px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
          >
            Manage profiles…
          </button>
        </div>
      )}
      {managing &&
        createPortal(
          <ProfileManagerSheet
            onClose={() => {
              setManaging(false)
            }}
          />,
          document.body,
        )}
    </div>
  )
}
