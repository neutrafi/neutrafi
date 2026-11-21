import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { ProfileSummary } from '@/types'

/**
 * Saved headphone corrections, read from the profile store. The Calibrate hub
 * card and the Headphones page both use this, so the count and the list agree.
 * `null` while loading.
 */
export function useHeadphoneProfiles(revision = 0): ProfileSummary[] | null {
  const [profiles, setProfiles] = useState<ProfileSummary[] | null>(null)
  useEffect(() => {
    let cancelled = false
    api
      .profileList()
      .then((list) => {
        if (!cancelled) setProfiles(list.profiles.filter((profile) => profile.kind === 'headphone'))
      })
      .catch(() => {
        if (!cancelled) setProfiles([])
      })
    return () => {
      cancelled = true
    }
  }, [revision])
  return profiles
}
