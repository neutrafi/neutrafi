import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { RemoteDevice } from '@/types'

/**
 * The paired phone a survey measures with: the one with `phoneId`, or the only
 * paired one while no phone has joined. Null when it is not known which it is.
 */
export function usePhone(phoneId: string | undefined): RemoteDevice | null {
  const [phones, setPhones] = useState<RemoteDevice[]>([])
  useEffect(() => {
    let cancelled = false
    api
      .remoteDevicesList()
      .then(({ devices }) => {
        if (!cancelled) setPhones(devices)
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [phoneId])
  if (phoneId) return phones.find((phone) => phone.id === phoneId) ?? null
  return phones.length === 1 ? phones[0] : null
}
