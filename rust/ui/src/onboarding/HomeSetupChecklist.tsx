import { CircleCheck, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import { hostPermissions, hostPluginStatus } from '@/lib/hostApi'
import { cn } from '@/lib/utils'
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

export type StepState = 'done' | 'current' | 'todo'

const STATE_TEXT: Record<StepState, string> = { done: ', done', current: ', next step', todo: '' }

/** Tile state per item: the first open item is the current one (design 28 stepTile). */
export function stepStates(items: ReadonlyArray<{ done: boolean }>): StepState[] {
  const current = items.findIndex((item) => !item.done)
  return items.map((item, index) => (item.done ? 'done' : index === current ? 'current' : 'todo'))
}

/**
 * Home task card (decision 13). Shows every setup step as a tile (done, next,
 * still open); each tile runs its action. It disappears when everything is
 * done or the user dismisses it. Hidden until the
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

  const states = stepStates(items)

  return (
    <section
      className="nf-card p-5"
      aria-labelledby="setup-checklist-title"
      data-testid="setup-checklist"
    >
      <div className="flex items-center justify-between gap-2">
        <h2
          id="setup-checklist-title"
          className="text-[16px] font-semibold leading-5 tracking-[-0.01em]"
        >
          Finish setting up
        </h2>
        <div className="flex items-center gap-1">
          <span className="text-[12px] font-medium tabular-nums text-[var(--nf-color-text-secondary)]">
            {doneCount} of {items.length} done
          </span>
          <button
            type="button"
            aria-label="Dismiss"
            title="Dismiss"
            onClick={() => updateOnboarding({ checklistDismissed: true })}
            className="-my-1 -mr-1.5 inline-flex h-6 w-6 items-center justify-center rounded-full text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
      <div
        className="nf-meter-track mt-2.5 h-1.5 !overflow-visible"
        role="progressbar"
        aria-label="Setup progress"
        aria-valuemin={0}
        aria-valuemax={items.length}
        aria-valuenow={doneCount}
        aria-valuetext={`${doneCount} of ${items.length} done`}
      >
        <span
          className="nf-meter-fill min-w-1.5"
          style={{ width: `${(doneCount / items.length) * 100}%` }}
        />
      </div>
      <ol className="mt-[15px] grid grid-cols-5 gap-2.5">
        {items.map((item, index) => {
          const state = states[index]
          return (
            <li
              key={item.id}
              className="group relative min-w-0"
              data-testid={`checklist-${item.id}`}
              data-state={state}
            >
              <button
                type="button"
                className="nf-step h-full w-full"
                data-state={state}
                title={item.hint}
                onClick={item.run}
              >
                <span className="flex items-center justify-between gap-1">
                  <span className="nf-step-badge" aria-hidden="true">
                    {state === 'done' ? (
                      <CircleCheck className="h-4 w-4" strokeWidth={2} />
                    ) : (
                      index + 1
                    )}
                  </span>
                  {state === 'current' && (
                    <span className="nf-step-chip" aria-hidden="true">
                      Next
                    </span>
                  )}
                </span>
                <span
                  className={cn(
                    'text-[12.5px] leading-4',
                    state === 'current' ? 'font-semibold' : 'font-medium',
                  )}
                >
                  {item.label}
                </span>
                <span className="sr-only">
                  {`${STATE_TEXT[state]}${item.optional ? ', optional' : ''}. ${item.action}`}
                </span>
              </button>
              {item.skip && state !== 'done' && (
                <button
                  type="button"
                  onClick={item.skip}
                  aria-label={`Not now: ${item.label}`}
                  className="absolute bottom-2 right-2 rounded-full px-1.5 py-0.5 text-[10.5px] font-medium text-[var(--nf-color-text-secondary)] opacity-0 transition-opacity hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100"
                >
                  Not now
                </button>
              )}
            </li>
          )
        })}
      </ol>
    </section>
  )
}
