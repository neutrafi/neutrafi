import { useEffect, useState } from 'react'
import { hostPermissions, type HostPermissions } from '@/lib/hostApi'

/** Host permissions and platform capability, read once per mounted screen. */
export function useHostPermissions(): HostPermissions | null {
  const [perms, setPerms] = useState<HostPermissions | null>(null)
  useEffect(() => {
    let disposed = false
    hostPermissions().then(
      (next) => {
        if (!disposed) setPerms(next)
      },
      () => {},
    )
    return () => {
      disposed = true
    }
  }, [])
  return perms
}
