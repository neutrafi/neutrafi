import type { ComponentType } from 'react'
import { EmptyState } from '@/components/EmptyState'
import type { AppTabId } from '@/components/TabBar'

export interface PlaceholderSpec {
  tab: Exclude<AppTabId, 'home' | 'sound' | 'settings'>
  title: string
  purpose: string
  emptyTitle: string
  emptyBody: string
  designRef: string
}

export const PLACEHOLDERS: Record<
  Exclude<AppTabId, 'home' | 'sound' | 'settings'>,
  PlaceholderSpec
> = {
  calibrate: {
    tab: 'calibrate',
    title: 'Calibrate',
    purpose: 'Measure speakers and rooms, import headphone profiles, and verify the result.',
    emptyTitle: 'Calibration arrives next',
    emptyBody:
      'The guided room survey, headphone import and verification flow are specified in the Daylight Studio design. This browser preview does not fake a measurement.',
    designRef: 'the interface spec §3 · design/renders/preview',
  },
  check: {
    tab: 'check',
    title: 'Check',
    purpose: 'Translation check, mono, L/R solo, reference level and A/B comparison.',
    emptyTitle: 'Listening checks arrive next',
    emptyBody:
      'The check surfaces are fully specified but intentionally not implemented in this preview. No simulated measurements are shown.',
    designRef: 'the interface spec §5 · design/renders/preview',
  },
  apps: {
    tab: 'apps',
    title: 'Apps',
    purpose: 'Per-app volume and mute, with DAW exclusions for processing.',
    emptyTitle: 'Per-app control arrives next',
    emptyBody:
      'App rows, exclusion rules and the add-application overlay are designed in the Daylight Studio system but are not part of this front-end pass.',
    designRef: 'the interface spec §6 · design/renders/preview',
  },
  outputs: {
    tab: 'outputs',
    title: 'Outputs',
    purpose: 'Devices, routes, groups, sample rate and per-output default profiles.',
    emptyTitle: 'Output routing arrives next',
    emptyBody:
      'Device and route management stays behind the existing Tauri commands in this pass. The designed screens are ready for the next implementation step.',
    designRef: 'the interface spec §7 · design/renders/preview',
  },
}

export function PlaceholderPage({
  title,
  purpose,
  emptyTitle,
  emptyBody,
  designRef,
}: PlaceholderSpec & { icon?: ComponentType }) {
  return (
    <div className="nf-page">
      <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">{title}</h1>
      <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        {purpose}
      </p>
      <div className="mt-6 max-w-[760px]">
        <EmptyState title={emptyTitle} body={emptyBody} designRef={designRef} />
      </div>
    </div>
  )
}
