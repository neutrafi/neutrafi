import type { ReactNode } from 'react'
import type { HubStateTone } from '@/pages/calibrate/calibrateMock'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import type { CalibrateRoute } from '@/pages/calibrate/CalibrateHub'

/** Why room measurement is off here, and the imports that do work on this system. */
export function RoomUnavailableNote({
  onNavigate,
}: {
  onNavigate: (route: CalibrateRoute) => void
}) {
  return (
    <>
      {ROOM_MEASUREMENT_UNAVAILABLE} On this system you can{' '}
      <TextButton onClick={() => onNavigate('headphones')}>import a headphone profile</TextButton>,{' '}
      <TextButton onClick={() => onNavigate('import-ir')}>import an impulse response</TextButton>,
      or use EQ.
    </>
  )
}

/** Status pill tone (styles.css .nf-badge): status colours stay fixed, a draft uses the accent. */
const STATE_TONES: Record<HubStateTone, string> = {
  done: 'live',
  partly: 'accent',
  empty: 'neutral',
  stale: 'warning',
  draft: 'accent',
}

export function StatePill({ tone, label }: { tone: HubStateTone; label: string }) {
  return (
    <span className="nf-badge !h-5 !gap-1.5 !px-2 !text-[10.5px]" data-tone={STATE_TONES[tone]}>
      <span className="nf-badge-dot !h-1.5 !w-1.5" aria-hidden="true" />
      {label}
    </span>
  )
}

/** Accent text button, used for secondary actions inside the rail cards. */
export function TextButton({
  onClick,
  children,
  className = '',
}: {
  onClick: () => void
  children: ReactNode
  className?: string
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`text-[12px] font-semibold text-[var(--nf-accent-ink)] hover:underline ${className}`}
    >
      {children}
    </button>
  )
}
