import { Check, ChevronDown } from 'lucide-react'
import { useEffect, useId, useRef, useState, type ComponentType } from 'react'
import { createPortal } from 'react-dom'
import { ProfileManagerSheet } from '@/components/ProfileManagerSheet'
import { useOutputView } from '@/hooks/useOutputView'
import * as api from '@/lib/api'
import { isTauri } from '@/lib/api'
import { moveInMenu } from '@/lib/menuKeys'
import { profileRequestFromPath, type ProfileRequest } from '@/lib/profileManage'
import { FALLBACK_PROFILE_SUMMARIES, FLAT_PROFILE_ID } from '@/lib/profiles'
import { measuredAtFromProfile, profileAgeLabel } from '@/lib/reminder'
import { NAVIGATE_EVENT, type NavigateDetail } from '@/onboarding/navigation'
import type { ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

// Cut like `truncate`, but the chip may become narrower than its text.
const ONE_LINE = 'line-clamp-1 break-all'
const SECOND_LINE = `${ONE_LINE} text-[11px] leading-[14px] text-[var(--nf-color-text-secondary)]`

interface ProfileChipProps {
  activeId: string
  profiles?: ReadonlyArray<ProfileSummary>
  onSelect: (profile: ProfileSummary) => void
  className?: string
  /** The main window: with no profiles, the chip still opens Manage profiles to create or import one. */
  manageWhenEmpty?: boolean
  /** The main window: the outputs above the profiles. */
  OutputRows?: ComponentType<{ profiles: ReadonlyArray<ProfileSummary>; onDone: () => void }>
}

/**
 * The correction that is chosen, and the menu to choose another. In the main
 * window it also says whose sound the window shows, and the menu lists the
 * outputs. The popover has no output view, so there it is the profile alone.
 */
export function ProfileChip({
  activeId,
  profiles,
  onSelect,
  className,
  manageWhenEmpty = false,
  OutputRows,
}: ProfileChipProps) {
  const { outputs, shown: output } = useOutputView()
  const [open, setOpen] = useState(false)
  const [managing, setManaging] = useState(false)
  const [request, setRequest] = useState<ProfileRequest | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const menuId = useId()
  // Built-in summaries stand in only for the browser preview; the app shows none.
  const all = profiles && profiles.length > 0 ? profiles : isTauri ? [] : FALLBACK_PROFILE_SUMMARIES
  // A profile without a correction changes nothing here; Flat stands for all of them.
  const list = all.filter(
    ({ id, kind }) => kind !== 'flat' || id === FLAT_PROFILE_ID || id === activeId,
  )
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
    rootRef.current?.querySelector<HTMLElement>('[role^="menuitem"]')?.focus()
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
        className="nf-control inline-flex h-8 max-w-full items-center gap-2 rounded-full pl-3 pr-2.5 text-left"
        data-testid="profile-chip"
      >
        {active ? (
          <span
            className={cn(
              'h-2 w-2 shrink-0 rounded-full',
              (output ? !output.playing : active.kind === 'flat')
                ? 'bg-[var(--nf-color-text-tertiary)]'
                : 'bg-[var(--accent)] shadow-[0_0_6px_var(--nf-glow)]',
            )}
            aria-hidden="true"
          />
        ) : null}
        <span className="min-w-0 text-[13px] font-medium text-foreground">
          {output && (
            <span className={cn(ONE_LINE, 'leading-4')} data-testid="output-name">
              {output.name}
              <span className="sr-only">{output.playing ? ', playing' : ', not playing'}</span>
            </span>
          )}
          {output && active ? (
            <span className={SECOND_LINE}>
              {active.name}
              {ageLabel && <span data-testid="profile-age"> · {ageLabel}</span>}
            </span>
          ) : (
            <span className={cn(ONE_LINE, 'leading-4')}>{active?.name ?? 'No profiles found'}</span>
          )}
          {!output && ageLabel && (
            <span className={SECOND_LINE} data-testid="profile-age">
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
          aria-label={output ? 'Outputs and corrections' : 'Profiles'}
          onKeyDown={moveInMenu}
          className={cn(
            'nf-menu absolute right-0 z-50 mt-2 max-h-[calc(100dvh-72px)] animate-nf-rise-in overflow-y-auto [&>*]:shrink-0',
            outputs.length > 1 ? 'w-[340px]' : 'w-[286px]',
          )}
        >
          {OutputRows && outputs.length > 1 && (
            <OutputRows
              profiles={all}
              onDone={() => {
                setOpen(false)
                buttonRef.current?.focus()
              }}
            />
          )}
          <p className="nf-eyebrow truncate px-2.5 pb-1.5 pt-1">
            {output ? `Correction for ${output.name}` : 'Profiles'}
          </p>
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
