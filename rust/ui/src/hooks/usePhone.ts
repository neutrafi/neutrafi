import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { RemoteDevice } from '@/types'

/**
 * The paired phones, and the one a survey measures with: the one with `phoneId`,
 * or the only one while no phone has joined. Null when it is not known which it is.
 */
export function usePhone(phoneId: string | undefined): {
  phone: RemoteDevice | null
  paired: RemoteDevice[]
} {
  const [paired, setPaired] = useState<RemoteDevice[]>([])
  useEffect(() => {
    let cancelled = false
    api
      .remoteDevicesList()
      .then(({ devices }) => {
        if (!cancelled) setPaired(devices)
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [phoneId])
  const known = paired.find((phone) => phone.id === phoneId) ?? null
  return { phone: phoneId || paired.length !== 1 ? known : paired[0], paired }
}
