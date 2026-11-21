import { Circle } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { hostPermissions, hostPluginStatus } from '@/lib/hostApi'
import type { AppTabId } from '@/components/TabBar'
import { navigateTo } from './navigation'
import { openWizard, updateOnboarding, useOnboarding } from './onboardingStore'

/** Profiles every install starts with; anything else was made by the user. */
const STARTER_PROFILE_IDS = new Set(['studio-room', 'flat'])

interface Facts {
  micAuthorized: boolean | null
  hasUserProfile: boolean | null
  pluginInstalled: boolean | null
  phonePaired: boolean | null
}

const UNKNOWN: Facts = {
  micAuthorized: null,
  hasUserProfile: null,
  pluginInstalled: null,
  phonePaired: null,
}

async function loadFacts(): Promise<Facts> {
  const [perms, profiles, plugin, phones] = await Promise.allSettled([
    hostPermissions(),
    api.profileList(),
    hostPluginStatus(),
    api.remoteDevicesList(),
  ])
  return {
    // "unsupported" means this system has no microphone prompt to complete.
    micAuthorized:
      perms.status === 'fulfilled'
        ? perms.value.microphone === 'authorized' || perms.value.microphone === 'unsupported'
        : null,
    hasUserProfile:
      profiles.status === 'fulfilled'
        ? profiles.value.profiles.some((profile) => !STARTER_PROFILE_IDS.has(profile.id))
        : null,
    pluginInstalled: plugin.status === 'fulfilled' ? plugin.value.installed.length > 0 : null,
    phonePaired: phones.status === 'fulfilled' ? phones.value.devices.length > 0 : null,
  }
}

interface Item {
  id: string
  label: string
  hint: string
  done: boolean
  optional?: boolean
  action: string
  run: () => void
  skip?: () => void
}

export function buildChecklist(
  facts: Facts,
  flags: { outputConfirmed: boolean; pluginSkipped: boolean; phoneSkipped: boolean },
  go: (tab: AppTabId, section?: Parameters<typeof navigateTo>[1]) => void,
): Item[] {
  return [
    {
      id: 'output',
      label: 'Choose your output',
      hint: 'Pick the speakers or headphones you listen on.',
      done: flags.outputConfirmed,
      action: 'Choose output',
      run: openWizard,
    },
    {
      id: 'permissions',
      label: 'Allow microphone access',
      hint: 'Needed only to measure your room.',
      done: facts.micAuthorized === true,
      action: 'Review permissions',
      run: () => go('settings', 'permissions'),
    },
    {
      id: 'correction',
      label: 'Correct your sound',
      hint: 'Measure your room or import a headphone profile.',
      done: facts.hasUserProfile === true,
      action: 'Open Calibrate',
      run: () => go('calibrate'),
    },
    {
      id: 'plugin',
      label: 'Set up the plugin',
      hint: 'Optional. Bring the same correction into your music software.',
      done: facts.pluginInstalled === true || flags.pluginSkipped,
      optional: true,
      action: 'Plugin settings',
      run: () => go('settings', 'plugin'),
      skip: () => updateOnboarding({ pluginSkipped: true }),
    },
    {
      id: 'phone',
      label: 'Pair a phone',
      hint: 'Optional. Use a phone as the measurement microphone.',
      done: facts.phonePaired === true || flags.phoneSkipped,
      optional: true,
      action: 'Pair a phone',
      run: () => go('settings', 'remote'),
      skip: () => updateOnboarding({ phoneSkipped: true }),
    },
  ]
}

/**
 * Home task card (decision 13). Lists what the first-run wizard left open and
 * disappears when everything is done or the user dismisses it. Hidden until the
 * wizard has been finished or skipped once.
 */
export function HomeSetupChecklist() {
  const { state } = useOnboarding()
  const [facts, setFacts] = useState<Facts>(UNKNOWN)
  const [loaded, setLoaded] = useState(false)

  useEffect(() => {
    if (!state.wizardDone) return
    let cancelled = false
    const refresh = () =>
      void loadFacts().then((next) => {
        if (cancelled) return
        setFacts(next)
        setLoaded(true)
      })
    refresh()
    window.addEventListener('focus', refresh)
    return () => {
      cancelled = true
      window.removeEventListener('focus', refresh)
    }
  }, [state.wizardDone, state.outputConfirmed, state.pluginSkipped, state.phoneSkipped])

  if (!state.wizardDone || state.checklistDismissed || !loaded) return null

  const items = buildChecklist(facts, state, navigateTo)
  const doneCount = items.filter((item) => item.done).length
  if (doneCount === items.length) return null

  return (
    <section
      className="nf-card mb-3 p-3"
      aria-labelledby="setup-checklist-title"
      data-testid="setup-checklist"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 id="setup-checklist-title" className="text-[15px] font-semibold">
            Finish setting up
          </h2>
          <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
            {doneCount} of {items.length} done
          </p>
        </div>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => updateOnboarding({ checklistDismissed: true })}
        >
          Dismiss
        </Button>
      </div>
      <ul className="mt-2 flex flex-col gap-1">
        {items
          .filter((item) => !item.done)
          .map((item) => (
            <li
              key={item.id}
              className="flex flex-wrap items-center gap-3 rounded-control border border-[var(--nf-color-border-subtle)] px-2.5 py-1"
              title={item.hint}
              data-testid={`checklist-${item.id}`}
            >
              <Circle
                className="h-3.5 w-3.5 shrink-0 text-[var(--nf-color-text-tertiary)]"
                aria-hidden="true"
              />
              <span className="min-w-0 flex-1">
                <span className="block text-[13px] font-medium">
                  {item.label}
                  {item.optional && (
                    <span className="ml-2 text-[10px] font-normal text-[var(--nf-color-text-tertiary)]">
                      Optional
                    </span>
                  )}
                </span>
              </span>
              <span className="flex gap-1.5">
                {item.skip && (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={item.skip}
                    aria-label={`Not now: ${item.label}`}
                  >
                    Not now
                  </Button>
                )}
                <Button size="sm" variant="secondary" onClick={item.run}>
                  {item.action}
                </Button>
              </span>
            </li>
          ))}
      </ul>
    </section>
  )
}
