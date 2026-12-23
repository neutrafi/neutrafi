import { useCallback, useEffect, useEffectEvent, useRef, useState } from 'react'
import { open, save } from '@tauri-apps/plugin-dialog'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { releaseRefine } from '@/lib/capturePersistence'
import { getOutputsState } from '@/lib/outputsApi'
import { outputEntries } from '@/lib/outputView'
import {
  deleteBlockedReason,
  duplicateProfile,
  importedProfile,
  profileFileName,
  profileHandoffPath,
  renameProfile,
  type ProfileRequest,
} from '@/lib/profileManage'
import { outputSounds } from '@/lib/soundsApi'
import { isPopoverRoute, openMain } from '@/popover/trayApi'
import type { ProfileList } from '@/types'

const PROFILE_FILTERS = [{ name: 'Neutrafi profile', extensions: ['json'] }]

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** Tell the shell to re-read the profile list (it listens for this event). */
function announceChange() {
  window.dispatchEvent(new Event('neutrafi:profiles-changed'))
}

/** The native Open and Save panels exist only in the desktop app. */
function requireDesktop() {
  if (!api.isTauri) throw new Error('Import and export need the Neutrafi desktop app.')
}

/**
 * Manage profiles (F-10): rename, duplicate, export, import and delete, using
 * the same profile commands as the rest of the app. Outputs that use a deleted
 * profile have no correction afterwards; switching profiles stays in the chip menu.
 *
 * In the popover, import and export hand off to the main window: the popover
 * hides when it loses focus, which closes the file panel before it can be used.
 * `request` starts that import or export when the main window opens the sheet.
 */
export function ProfileManagerSheet({
  request,
  onClose,
}: {
  request?: ProfileRequest | null
  onClose: () => void
}) {
  const [list, setList] = useState<ProfileList | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [editing, setEditing] = useState<{ id: string; name: string } | null>(null)
  const [confirmDelete, setConfirmDelete] = useState<{ id: string; usedOn: string } | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  // The row that was used last gets the focus back when its buttons change.
  const [lastRow, setLastRow] = useState<string | null>(null)
  const handled = useRef<ProfileRequest | null>(null)
  const inPopover = isPopoverRoute()

  const reload = useCallback(async () => {
    try {
      setList(await api.profileList())
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }, [])
  useEffect(() => {
    let cancelled = false
    api
      .profileList()
      .then((next) => !cancelled && setList(next))
      .catch((e: unknown) => !cancelled && setError(messageOf(e)))
    return () => {
      cancelled = true
    }
  }, [])

  /** Run one action; a task that returns null was cancelled and changes nothing. */
  const run = async (task: () => Promise<string | null>) => {
    try {
      const done = await task()
      if (done === null) return
      setError(null)
      setNotice(done)
      await reload()
      announceChange()
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  const commitRename = () => {
    if (!editing) return
    const name = editing.name.trim()
    if (!name) {
      setError('A profile needs a name.')
      return
    }
    void run(async () => {
      const profile = await api.profileGet(editing.id)
      await api.profileSave(renameProfile(profile, name))
      setEditing(null)
      return `Renamed to ${name}.`
    })
  }

  const duplicate = (id: string) =>
    void run(async () => {
      const profile = await api.profileGet(id)
      // Fresh ids, so a profile saved since this sheet opened is never replaced.
      const rows = (await api.profileList()).profiles
      const copy = duplicateProfile(
        profile,
        rows.map((row) => row.id),
      )
      await api.profileCreate(copy)
      return `Created ${copy.name}.`
    })

  /** Popover: show the main window's profile manager, which runs the request. */
  const handOff = (next: ProfileRequest) => {
    openMain('home', undefined, profileHandoffPath(next)).then(onClose, (e: unknown) =>
      setError(messageOf(e)),
    )
  }

  const exportProfile = (id: string, name: string) => {
    if (inPopover) return handOff({ action: 'export', id })
    void run(async () => {
      requireDesktop()
      const path = await save({ defaultPath: profileFileName(name), filters: PROFILE_FILTERS })
      if (!path) return null
      await api.profileExport(id, path)
      return `Exported ${name} to ${path}.`
    })
  }

  const importProfile = () => {
    if (inPopover) return handOff({ action: 'import' })
    void run(async () => {
      requireDesktop()
      const path = await open({ multiple: false, directory: false, filters: PROFILE_FILTERS })
      if (typeof path !== 'string') return null
      const profile = await api.profileImport(path)
      // Fresh ids, so a profile saved since this sheet opened is never replaced.
      const rows = (await api.profileList()).profiles
      const imported = importedProfile(
        profile,
        rows.map((row) => row.id),
        rows.map((row) => row.name),
      )
      await api.profileCreate(imported)
      return imported.id === profile.id && imported.name === profile.name
        ? `Imported ${profile.name}.`
        : `Imported ${profile.name} as “${imported.name}”. Your existing profiles are unchanged.`
    })
  }

  // Runs each handed-off request once; StrictMode runs effects twice in development.
  const startRequest = useEffectEvent(async (next: ProfileRequest) => {
    if (next.action === 'import') return importProfile()
    try {
      exportProfile(next.id, (await api.profileGet(next.id)).name)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  })
  useEffect(() => {
    if (!request || handled.current === request) return
    handled.current = request
    void startRequest(request)
  }, [request])

  const remove = (id: string, name: string) =>
    void run(async () => {
      await api.profileDelete(id)
      // A failed release only leaves recordings behind; the profile is gone.
      await releaseRefine(id).catch(() => undefined)
      setConfirmDelete(null)
      return `Deleted ${name}.`
    })

  const profiles = list?.profiles ?? []
  // Read here: the popover shows this sheet too, and it keeps no list of the outputs.
  const askDelete = async (id: string) => {
    const usedOn = await Promise.all([getOutputsState(), outputSounds()]).then(
      ([state, sounds]) =>
        outputEntries(state, sounds)
          .filter((output) => output.sound.correction === id)
          .map((output) => output.name)
          .join(', '),
      () => 'Every output that uses it',
    )
    setConfirmDelete({ id, usedOn })
  }

  return (
    <AccessibleDialog
      title="Manage profiles"
      description="Rename, copy, export or delete your profiles, or import one saved on another computer. Use the profile menu to switch."
      onClose={onClose}
      testId="manage-profiles"
      widthClass="max-w-[560px]"
      closeLabel="Close manage profiles"
      footer={
        <>
          <Button variant="secondary" onClick={importProfile}>
            Import…
          </Button>
          <Button onClick={onClose}>Done</Button>
        </>
      }
    >
      {error && (
        <p
          role="alert"
          data-tone="danger"
          className="nf-notice mb-3 px-3.5 py-2.5 text-[12px] leading-[18px]"
        >
          {error}
        </p>
      )}
      {notice && !error && (
        <p
          role="status"
          data-tone="live"
          className="nf-notice mb-3 px-3.5 py-2.5 text-[12px] leading-[18px]"
          data-testid="manage-profiles-notice"
        >
          {notice}
        </p>
      )}
      {list === null && !error && (
        <p className="text-[12px] text-[var(--nf-color-text-secondary)]">Loading profiles…</p>
      )}
      <ul
        className="nf-tile divide-y divide-[var(--nf-color-border-subtle)] overflow-hidden !rounded-[14px] empty:hidden"
        aria-label="Profiles"
      >
        {profiles.map((profile) => {
          const isActive = profile.id === list?.activeId
          const blocked = deleteBlockedReason(profile.id)
          const isEditing = editing?.id === profile.id
          const autofocus = lastRow === profile.id || undefined
          return (
            <li key={profile.id} data-testid={`manage-row-${profile.id}`} className="px-4 py-3">
              <div className="flex flex-wrap items-center gap-2">
                <div className="min-w-0 flex-1">
                  {isEditing ? (
                    <form
                      className="flex items-center gap-2"
                      onSubmit={(event) => {
                        event.preventDefault()
                        commitRename()
                      }}
                    >
                      <label className="sr-only" htmlFor={`rename-${profile.id}`}>
                        {`Name for ${profile.name}`}
                      </label>
                      <input
                        id={`rename-${profile.id}`}
                        data-autofocus={autofocus}
                        value={editing.name}
                        maxLength={80}
                        onChange={(event) =>
                          setEditing({ id: profile.id, name: event.target.value })
                        }
                        onKeyDown={(event) => {
                          if (event.key === 'Escape') {
                            event.stopPropagation()
                            setEditing(null)
                          }
                        }}
                        className="nf-field h-8 min-w-0 flex-1 px-3.5 text-[13px]"
                      />
                      <Button type="submit" size="sm">
                        Save
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        onClick={() => setEditing(null)}
                      >
                        Cancel
                      </Button>
                    </form>
                  ) : (
                    <>
                      <p className="flex min-w-0 items-center gap-2 text-[13px] font-medium">
                        <span
                          className={
                            isActive
                              ? 'h-2 w-2 shrink-0 rounded-full bg-[var(--accent)] shadow-[0_0_6px_var(--nf-glow)]'
                              : 'h-2 w-2 shrink-0 rounded-full bg-[var(--nf-color-border-strong)]'
                          }
                          aria-hidden="true"
                        />
                        <span className="truncate" title={profile.name}>
                          {profile.name}
                        </span>
                      </p>
                      <p className="mt-0.5 flex items-center gap-2 pl-4 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                        {profile.meta}
                        {isActive && (
                          <span
                            className="nf-badge !h-5 shrink-0 !px-2 !text-[10.5px]"
                            data-tone="accent"
                          >
                            Active
                          </span>
                        )}
                      </p>
                    </>
                  )}
                </div>
                {!isEditing && confirmDelete?.id !== profile.id && (
                  <div className="flex gap-1.5">
                    <Button
                      size="sm"
                      variant="secondary"
                      aria-label={`Rename ${profile.name}`}
                      data-autofocus={autofocus}
                      onClick={() => {
                        setLastRow(profile.id)
                        setEditing({ id: profile.id, name: profile.name })
                      }}
                    >
                      Rename
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      aria-label={`Duplicate ${profile.name}`}
                      onClick={() => duplicate(profile.id)}
                    >
                      Duplicate
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      aria-label={`Export ${profile.name}`}
                      onClick={() => exportProfile(profile.id, profile.name)}
                    >
                      Export…
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      aria-label={`Delete ${profile.name}`}
                      disabled={blocked !== null}
                      title={blocked ?? undefined}
                      onClick={() => {
                        setLastRow(profile.id)
                        void askDelete(profile.id)
                      }}
                    >
                      Delete
                    </Button>
                  </div>
                )}
              </div>
              {blocked && !isEditing && (
                <p className="mt-1.5 pl-4 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  {blocked}
                </p>
              )}
              {confirmDelete?.id === profile.id && (
                <div
                  data-tone="danger"
                  className="nf-notice mt-2.5 flex flex-wrap items-center gap-2 px-3 py-2"
                  role="group"
                  aria-label="Confirm delete"
                >
                  <span className="mr-auto text-[12px]">
                    Delete {profile.name}?{' '}
                    {confirmDelete.usedOn &&
                      `${confirmDelete.usedOn} will play without a correction. `}
                    This cannot be undone.
                  </span>
                  <Button
                    size="sm"
                    variant="destructive"
                    onClick={() => remove(profile.id, profile.name)}
                  >
                    Delete profile
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    data-autofocus={autofocus}
                    onClick={() => setConfirmDelete(null)}
                  >
                    Cancel
                  </Button>
                </div>
              )}
            </li>
          )
        })}
      </ul>
    </AccessibleDialog>
  )
}
