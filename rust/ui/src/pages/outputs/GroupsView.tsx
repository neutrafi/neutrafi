import { CircleAlert, FlaskConical, Plus, RefreshCw, TriangleAlert } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { GroupCard } from '@/components/outputs/GroupCard'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { kHz } from './formatModel'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import {
  createGroup,
  deleteGroup,
  setGroupDestinationMuted,
  setGroupDestinationTrim,
  setGroupPlaying,
  type OutputGroup,
  type OutputsState,
} from '@/lib/outputsApi'
import { groupsNote, supportsGroups } from '@/lib/platform'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function CreateGroupDialog({
  state,
  onClose,
  onCreated,
}: {
  state: OutputsState
  onClose: () => void
  onCreated: (state: OutputsState) => void
}) {
  const [name, setName] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const toggle = (routeId: string, checked: boolean) => {
    setSelected((current) =>
      checked ? [...current, routeId] : current.filter((entry) => entry !== routeId),
    )
    setError(null)
  }

  const submit = async () => {
    setBusy(true)
    setError(null)
    try {
      const next = await createGroup(name, selected)
      onCreated(next)
      onClose()
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AccessibleDialog
      title="New group"
      description="Groups play the same mix on several outputs. Devices must already share a sample rate."
      eyebrow="Experimental · macOS only"
      onClose={onClose}
      testId="new-group-dialog"
      closeLabel="Close new group"
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="button"
            disabled={busy || selected.length < 2 || !name.trim()}
            title={
              !name.trim()
                ? 'Enter a name first.'
                : selected.length < 2
                  ? 'Pick two or more routes first.'
                  : undefined
            }
            onClick={() => void submit()}
          >
            {busy ? 'Creating…' : 'Create group'}
          </Button>
        </>
      }
    >
      <label htmlFor="group-name" className="nf-group-label">
        Name
      </label>
      <Input
        id="group-name"
        data-autofocus
        className="mt-1.5"
        placeholder="Studio pair"
        value={name}
        onChange={(event) => {
          setName(event.target.value)
          setError(null)
        }}
      />
      <p className="nf-group-label mt-4">Destinations · pick two or more</p>
      <ul className="mt-2 space-y-1.5" aria-label="Group destination routes">
        {state.routes.map((route) => {
          const device = state.devices.find((entry) => entry.id === route.deviceId)
          const id = `group-route-${route.id}`
          return (
            <li
              key={route.id}
              className="nf-well flex items-center gap-2.5 px-3 py-2"
              data-selected={selected.includes(route.id)}
            >
              <Checkbox
                id={id}
                checked={selected.includes(route.id)}
                disabled={route.unavailable}
                onCheckedChange={(checked) => toggle(route.id, checked === true)}
              />
              <label htmlFor={id} className="min-w-0 flex-1">
                <span className="block truncate text-[13px] font-medium">{route.name}</span>
                <span className="block text-[11.5px] text-[var(--nf-color-text-tertiary)]">
                  {device?.name ?? 'Missing device'} ·{' '}
                  {device ? `${(device.sampleRate / 1000).toFixed(1)} kHz` : '—'}
                </span>
              </label>
              {route.unavailable && (
                <span className="text-[11.5px] font-medium text-[var(--nf-color-feedback-danger)]">
                  Unavailable
                </span>
              )}
            </li>
          )
        })}
      </ul>
      {selected.length === 1 && (
        <p className="mt-2 text-[12px] font-medium text-[var(--nf-color-feedback-warning)]">
          Pick one more route.
        </p>
      )}
      {error && (
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}
    </AccessibleDialog>
  )
}

export function GroupsView({
  state,
  sound,
  onState,
  onNotice,
  onReload,
}: {
  state: OutputsState
  sound: (id: string) => ReactNode
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
  onReload: () => Promise<unknown>
}) {
  const supported = supportsGroups(state.platform) && (state.capabilities?.groups ?? true)
  const playbackSupported = state.capabilities?.groupPlayback ?? true
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<OutputGroup | null>(null)
  const [busy, setBusy] = useState(false)
  const note = groupsNote(state.platform)

  const run = async (action: () => Promise<OutputsState>, notice?: string) => {
    try {
      onState(await action())
      if (notice) onNotice(notice)
    } catch (error) {
      onNotice(messageOf(error))
    }
  }

  return (
    <div className="mt-5">
      <div className="flex flex-wrap items-center justify-between gap-2 px-1">
        <div className="flex flex-wrap items-center gap-2.5">
          <h2 className="text-[15px] font-semibold">Groups</h2>
          <span className="nf-badge" data-tone="measuring">
            <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" />
            Experimental
          </span>
          <p className="nf-meta">macOS only · devices must share a sample rate</p>
        </div>
        <Button
          type="button"
          variant="secondary"
          size="sm"
          disabled={!supported}
          title={supported ? undefined : (note ?? 'Not supported on this platform')}
          onClick={() => setCreating(true)}
        >
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          New group
        </Button>
      </div>

      {note && (
        <PlatformNote className="mt-3" tone={supported ? 'info' : 'warning'} title="Groups">
          {note}
        </PlatformNote>
      )}

      {!playbackSupported && (
        <PlatformNote className="mt-3" tone="warning" title="Group playback is not wired">
          Groups can be configured and are saved, but this build has no multi-device aggregate
          engine. Play and Pause stay disabled instead of pretending the mix reached every output.
        </PlatformNote>
      )}

      {state.groups.map((group) => {
        const mismatch = group.error
        if (!mismatch) return null
        return (
          <div
            key={group.id}
            role="alert"
            className="nf-note mt-3 flex-wrap items-center"
            data-tone="danger"
          >
            <TriangleAlert aria-hidden="true" />
            <span className="min-w-0 flex-1 text-[var(--nf-color-text-primary)]">
              Devices disagree on sample rate for {group.name}: {kHz(mismatch.rates[0])} and{' '}
              {kHz(mismatch.rates[1])}. {group.name} can’t start until both devices share a rate.
            </span>
            <Button type="button" variant="secondary" size="sm" onClick={() => void onReload()}>
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
              Rescan devices
            </Button>
          </div>
        )
      })}

      {state.groups.length === 0 ? (
        <div className="mt-3">
          <EmptyState
            title="No groups"
            body="Groups play the same mix on several outputs. Pick two or more routes with a shared clock."
            icon={<FlaskConical className="h-5 w-5" aria-hidden="true" />}
            action={
              <Button
                type="button"
                size="sm"
                disabled={!supported}
                onClick={() => setCreating(true)}
              >
                New group
              </Button>
            }
          />
        </div>
      ) : (
        <div className="mt-3 grid gap-3">
          {state.groups.map((group) => (
            <GroupCard
              key={group.id}
              group={group}
              sound={sound(group.id)}
              routes={state.routes}
              disabled={!supported}
              playbackDisabled={!playbackSupported}
              playbackReason="Group playback needs the experimental multi-device aggregate engine."
              onTogglePlaying={() =>
                void run(
                  () => setGroupPlaying(group.id, !group.playing),
                  group.playing ? 'Group paused.' : 'Group playing.',
                )
              }
              onDestinationMuted={(routeId, muted) =>
                void run(() => setGroupDestinationMuted(group.id, routeId, muted))
              }
              onDestinationTrim={(routeId, trimDb) =>
                void run(() => setGroupDestinationTrim(group.id, routeId, trimDb))
              }
              onDelete={() => setDeleting(group)}
            />
          ))}
        </div>
      )}

      <PlatformNote className="mt-3" tone="warning" title="Qualification">
        Groups play the same mix on several outputs. Long-run stability is not qualified yet;
        devices must share a sample rate and you should stop playback before changing a clock.
      </PlatformNote>

      {creating && supported && (
        <CreateGroupDialog
          state={state}
          onClose={() => setCreating(false)}
          onCreated={(next) => {
            onState(next)
            onNotice('Group created. Press Play to hear it on all its outputs.')
          }}
        />
      )}

      {deleting && (
        <AccessibleDialog
          title={`Delete “${deleting.name}”?`}
          description="The group and its own sound settings are removed. Its routes and devices stay. If the group is playing, the sound goes back to the output in use."
          eyebrow="Groups"
          onClose={() => setDeleting(null)}
          testId="delete-group-dialog"
          closeLabel="Close delete group"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button type="button" variant="secondary" onClick={() => setDeleting(null)}>
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={busy}
                onClick={() => {
                  setBusy(true)
                  void run(() => deleteGroup(deleting.id), 'Group deleted.').finally(() => {
                    setBusy(false)
                    setDeleting(null)
                  })
                }}
              >
                Delete
              </Button>
            </>
          }
        >
          <p className="text-[12.5px] leading-5 text-[var(--nf-color-text-secondary)]">
            Each destination returns to its own route. No device settings are changed.
          </p>
        </AccessibleDialog>
      )}
    </div>
  )
}
