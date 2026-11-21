import { FlaskConical, Plus, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { GroupCard } from '@/components/outputs/GroupCard'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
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
          <Button type="button" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="button"
            disabled={busy || selected.length < 2 || !name.trim()}
            onClick={() => void submit()}
          >
            {busy ? 'Creating…' : 'Create group'}
          </Button>
        </>
      }
    >
      <label htmlFor="group-name" className="nf-eyebrow">
        Name
      </label>
      <Input
        id="group-name"
        data-autofocus
        className="mt-1"
        placeholder="Studio pair"
        value={name}
        onChange={(event) => {
          setName(event.target.value)
          setError(null)
        }}
      />
      <p className="mt-3 nf-eyebrow">Destinations · pick two or more</p>
      <ul className="mt-1 space-y-1" aria-label="Group destination routes">
        {state.routes.map((route) => {
          const device = state.devices.find((entry) => entry.id === route.deviceId)
          const id = `group-route-${route.id}`
          return (
            <li
              key={route.id}
              className="flex items-center gap-2 rounded-field border border-[var(--nf-color-border-subtle)] px-2.5 py-1.5"
            >
              <Checkbox
                id={id}
                checked={selected.includes(route.id)}
                disabled={route.unavailable}
                onCheckedChange={(checked) => toggle(route.id, checked === true)}
              />
              <label htmlFor={id} className="min-w-0 flex-1 text-[11px]">
                <span className="block truncate">{route.name}</span>
                <span className="block font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  {device?.name ?? 'Missing device'} ·{' '}
                  {device ? `${(device.sampleRate / 1000).toFixed(1)} kHz` : '—'}
                </span>
              </label>
              {route.unavailable && (
                <span className="font-mono text-[10px] text-[var(--nf-color-feedback-danger)]">
                  Unavailable
                </span>
              )}
            </li>
          )
        })}
      </ul>
      {selected.length === 1 && (
        <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
          Pick one more route.
        </p>
      )}
      {error && (
        <p
          role="alert"
          className="mt-2 rounded-field bg-[var(--nf-color-feedback-danger-surface)] px-2.5 py-1.5 text-[10px] text-[var(--nf-color-feedback-danger)]"
        >
          {error}
        </p>
      )}
    </AccessibleDialog>
  )
}

export function GroupsView({
  state,
  onState,
  onNotice,
  onReload,
}: {
  state: OutputsState
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
  onReload: () => Promise<void>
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
    <div className="mt-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1 rounded-badge bg-[var(--nf-color-feedback-measuring-surface)] px-1.5 py-0.5 font-mono text-[10px] font-semibold uppercase tracking-wide text-[var(--nf-color-feedback-measuring)]">
            <FlaskConical className="h-3 w-3" aria-hidden="true" />
            Experimental
          </span>
          <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            macOS only · devices must share a sample rate
          </p>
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

      {state.groups.some((group) => group.error) && (
        <div
          role="alert"
          className="mt-3 flex flex-wrap items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-feedback-danger-surface)] px-3 py-2 text-[10px] text-[var(--nf-color-feedback-danger)]"
        >
          <span className="min-w-0 flex-1">
            Devices disagree on sample rate: 48.0 kHz and 44.1 kHz. Studio pair can’t start until
            both devices share a rate.
          </span>
          <Button type="button" variant="secondary" size="sm" onClick={() => void onReload()}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            Rescan devices
          </Button>
        </div>
      )}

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
            onNotice('Group created. Start playback to crossfade destinations.')
          }}
        />
      )}

      {deleting && (
        <AccessibleDialog
          title={`Delete “${deleting.name}”?`}
          description="The group is removed. Playback falls back to the last single route; profiles using the group list it as unavailable."
          eyebrow="Groups"
          onClose={() => setDeleting(null)}
          testId="delete-group-dialog"
          closeLabel="Close delete group"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button type="button" variant="ghost" onClick={() => setDeleting(null)}>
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
          <p className="text-[11px] leading-5 text-[var(--nf-color-text-secondary)]">
            Each destination returns to its own route. No device settings are changed.
          </p>
        </AccessibleDialog>
      )}
    </div>
  )
}
