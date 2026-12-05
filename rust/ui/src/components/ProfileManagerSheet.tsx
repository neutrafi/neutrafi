import { useCallback, useEffect, useState } from 'react'
import { open, save } from '@tauri-apps/plugin-dialog'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import {
  deleteBlockedReason,
  duplicateProfile,
  importedProfile,
  profileFileName,
  renameProfile,
} from '@/lib/profileManage'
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
 * the same profile commands as the rest of the app. The active profile and the
 * last profile cannot be deleted; switching profiles stays in the chip menu.
 */
export function ProfileManagerSheet({ onClose }: { onClose: () => void }) {
  const [list, setList] = useState<ProfileList | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [editing, setEditing] = useState<{ id: string; name: string } | null>(null)
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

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
      const copy = duplicateProfile(
        profile,
        (list?.profiles ?? []).map((row) => row.id),
      )
      await api.profileSave(copy)
      return `Created ${copy.name}.`
    })

  const exportProfile = (id: string, name: string) =>
    void run(async () => {
      requireDesktop()
      const path = await save({ defaultPath: profileFileName(name), filters: PROFILE_FILTERS })
      if (!path) return null
      await api.profileExport(id, path)
      return `Exported ${name} to ${path}.`
    })

  const importProfile = () =>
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

  const remove = (id: string, name: string) =>
    void run(async () => {
      await api.profileDelete(id)
      setConfirmDelete(null)
      return `Deleted ${name}.`
    })

  const profiles = list?.profiles ?? []

  return (
    <AccessibleDialog
      title="Manage profiles"
      description="Rename, copy, export or delete your profiles, or import one saved on another Mac. Use the profile menu to switch."
      onClose={onClose}
      testId="manage-profiles"
      widthClass="max-w-[560px]"
      closeLabel="Close manage profiles"
      footer={
        <>
          <Button variant="secondary" onClick={importProfile}>
            Import…
          </Button>
          <Button variant="secondary" onClick={onClose}>
            Done
          </Button>
        </>
      }
    >
      {error && (
        <p role="alert" className="mb-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
      {notice && !error && (
        <p role="status" className="mb-2 text-[12px]" data-testid="manage-profiles-notice">
          {notice}
        </p>
      )}
      {list === null && !error && <p className="text-[12px]">Loading profiles…</p>}
      <ul className="flex flex-col gap-1.5" aria-label="Profiles">
        {profiles.map((profile) => {
          const isActive = profile.id === list?.activeId
          const blocked = deleteBlockedReason(profile.id, list?.activeId ?? null, profiles.length)
          const isEditing = editing?.id === profile.id
          return (
            <li
              key={profile.id}
              data-testid={`manage-row-${profile.id}`}
              className="rounded-control border border-[var(--nf-color-border-default)] px-3 py-2"
            >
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
                        data-autofocus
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
                        className="h-8 min-w-0 flex-1 rounded-control border border-[var(--nf-color-border-strong)] bg-card px-2 text-[13px]"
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
                      <p className="truncate text-[13px] font-medium">
                        {profile.name}
                        {isActive && (
                          <span className="ml-2 text-[10px] font-normal text-[var(--nf-color-text-secondary)]">
                            Active
                          </span>
                        )}
                      </p>
                      <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
                        {profile.meta}
                      </p>
                    </>
                  )}
                </div>
                {!isEditing && confirmDelete !== profile.id && (
                  <div className="flex gap-1.5">
                    <Button
                      size="sm"
                      variant="secondary"
                      aria-label={`Rename ${profile.name}`}
                      onClick={() => setEditing({ id: profile.id, name: profile.name })}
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
                      onClick={() => setConfirmDelete(profile.id)}
                    >
                      Delete
                    </Button>
                  </div>
                )}
              </div>
              {blocked && !isEditing && (
                <p className="mt-1 text-[10px] text-[var(--nf-color-text-tertiary)]">{blocked}</p>
              )}
              {confirmDelete === profile.id && (
                <div
                  className="mt-2 flex flex-wrap items-center gap-2"
                  role="group"
                  aria-label="Confirm delete"
                >
                  <span className="text-[12px]">Delete {profile.name}? This cannot be undone.</span>
                  <Button
                    size="sm"
                    variant="destructive"
                    onClick={() => remove(profile.id, profile.name)}
                  >
                    Delete profile
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => setConfirmDelete(null)}>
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
