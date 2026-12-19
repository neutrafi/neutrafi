import { Check, ChevronDown } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ProfileManagerSheet } from '@/components/ProfileManagerSheet'
import * as api from '@/lib/api'
import { isTauri } from '@/lib/api'
import { profileRequestFromPath, type ProfileRequest } from '@/lib/profileManage'
import { FALLBACK_PROFILE_SUMMARIES } from '@/lib/profiles'
import { measuredAtFromProfile, profileAgeLabel } from '@/lib/reminder'
import { NAVIGATE_EVENT, type NavigateDetail } from '@/onboarding/navigation'
import type { ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

interface ProfileChipProps {
  activeId: string
  profiles?: ReadonlyArray<ProfileSummary>
  onSelect: (profile: ProfileSummary) => void
  className?: string
  compact?: boolean
  /** The main window: with no profiles, the chip still opens Manage profiles to create or import one. */
  manageWhenEmpty?: boolean
}

export function ProfileChip({
  activeId,
  profiles,
  onSelect,
  className,
  compact = false,
  manageWhenEmpty = false,
}: ProfileChipProps) {
  const [open, setOpen] = useState(false)
  const [managing, setManaging] = useState(false)
  const [request, setRequest] = useState<ProfileRequest | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const menuId = useId()
  // Built-in summaries stand in only for the browser preview; the app shows none.
  const list =
    profiles && profiles.length > 0 ? profiles : isTauri ? [] : FALLBACK_PROFILE_SUMMARIES
  const active = list.find((profile) => profile.id === activeId) ?? list[0]
  const shownId = active?.id ?? ''
  const empty = active === undefined
  const chipDisabled = empty && !manageWhenEmpty
  // A summary carries no dates: the age comes from the profile document.
  const [age, setAge] = useState<{ id: string; label: string | null } | null>(null)
  const ageLabel = age && age.id === shownId ? age.label : null

  useEffect(() => {
    // The popover hands an import or export to this window as a navigation path.
    const onNavigate = (event: Event) => {
      const next = profileRequestFromPath((event as CustomEvent<NavigateDetail>).detail.path)
      if (!next) return
      setRequest(next)
      setManaging(true)
    }
    window.addEventListener(NAVIGATE_EVENT, onNavigate)
    return () => window.removeEventListener(NAVIGATE_EVENT, onNavigate)
  }, [])

  useEffect(() => {
    if (!shownId) return
    let cancelled = false
    const load = () => {
      void api.profileGet(shownId).then(
        (profile) => {
          if (cancelled) return
          const measuredAt = measuredAtFromProfile(profile)
          setAge({
            id: shownId,
            label: measuredAt ? profileAgeLabel(new Date(), measuredAt) : null,
          })
        },
        () => {
          if (!cancelled) setAge({ id: shownId, label: null })
        },
      )
    }
    load()
    // A re-measure saves the profile in place; re-read so the age stays true.
    window.addEventListener('neutrafi:profiles-changed', load)
    return () => {
      cancelled = true
      window.removeEventListener('neutrafi:profiles-changed', load)
    }
  }, [shownId])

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
        disabled={chipDisabled}
        onClick={() => setOpen((value) => !value)}
        className={cn(
          'nf-control inline-flex items-center gap-2 rounded-full text-left',
          compact ? 'h-7 max-w-[220px] px-2.5' : 'h-8 max-w-[280px] pl-3 pr-2.5',
        )}
        data-testid="profile-chip"
      >
        {active ? (
          <span
            className={cn(
              'h-2 w-2 shrink-0 rounded-full',
              active.kind === 'flat'
                ? 'bg-[var(--nf-color-text-tertiary)]'
                : 'bg-[var(--accent)] shadow-[0_0_6px_var(--nf-glow)]',
            )}
            aria-hidden="true"
          />
        ) : null}
        <span className="min-w-0 text-[13px] font-medium text-foreground">
          <span className="block truncate leading-4">{active?.name ?? 'No profiles found'}</span>
          {ageLabel && (
            <span
              className="block truncate text-[11px] leading-[14px] text-[var(--nf-color-text-secondary)]"
              data-testid="profile-age"
            >
              {ageLabel}
            </span>
          )}
        </span>
        {!chipDisabled && (
          <ChevronDown
            className={cn(
              'h-3.5 w-3.5 shrink-0 text-[var(--nf-color-text-tertiary)] transition-transform',
              open && 'rotate-180',
            )}
            aria-hidden="true"
          />
        )}
      </button>

      {open && !chipDisabled && (
        <div
          id={menuId}
          role="menu"
          aria-label="Profiles"
          className="nf-menu absolute right-0 z-50 mt-2 w-[286px] animate-nf-rise-in"
        >
          <p className="nf-eyebrow px-2.5 pb-1.5 pt-1">Profiles</p>
          {list.map((profile) => {
            const selected = profile.id === active?.id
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
                  'nf-menu-item flex w-full items-start gap-2 px-2.5 py-2 text-left transition-colors',
                  selected
                    ? 'bg-[var(--nf-color-action-ghost-bg-hover)]'
                    : 'hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                )}
              >
                <span className="mt-0.5 flex h-3.5 w-3.5 shrink-0 items-center justify-center">
                  {selected && (
                    <Check className="h-3 w-3 text-[var(--nf-accent-ink)]" aria-hidden="true" />
                  )}
                </span>
                <span className="min-w-0">
                  <span className="block truncate text-[13px] font-medium">{profile.name}</span>
                  <span className="block text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                    {profile.meta}
                  </span>
                </span>
              </button>
            )
          })}
          <div className="-mx-1.5 my-1.5 h-px bg-[var(--nf-color-border-subtle)]" />
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setOpen(false)
              setManaging(true)
            }}
            className="nf-menu-item w-full px-2.5 py-2 text-left text-[13px] font-medium transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
          >
            Manage profiles…
          </button>
        </div>
      )}
      {managing &&
        createPortal(
          <ProfileManagerSheet
            request={request}
            onClose={() => {
              setManaging(false)
              setRequest(null)
            }}
          />,
          document.body,
        )}
    </div>
  )
}
