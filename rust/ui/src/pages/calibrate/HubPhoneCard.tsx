import { useEffect, useState } from 'react'
import { QrCode, Wifi } from 'lucide-react'
import { PairingSheet } from '@/components/remote/PairingSheet'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { StatePill } from './HubParts'

/** The hub's phone card: pair a phone, or how to measure with the connected one. */
export function HubPhoneCard() {
  const [pairOpen, setPairOpen] = useState(false)
  const [connected, setConnected] = useState(false)

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const load = () => {
      void api
        .remoteStatus()
        .then((status) => {
          if (!cancelled) setConnected(status.connectedPhones > 0)
        })
        .catch(() => {
          // Without a status the card only offers pairing.
        })
    }
    load()
    void api
      .subscribeRemoteStatus(load)
      .then((off) => {
        if (cancelled) off()
        else unlisten = off
      })
      .catch(() => {
        // The browser preview has no event bridge.
      })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  return (
    <section
      data-testid="hub-phone"
      aria-labelledby="hub-phone-title"
      className="nf-card flex flex-col !p-0"
    >
      <div className="flex flex-wrap items-center gap-2 px-5 pt-5">
        <h2 id="hub-phone-title" className="text-[15px] font-semibold">
          Use your phone as the mic
        </h2>
        <StatePill
          tone={connected ? 'done' : 'empty'}
          label={connected ? 'Phone connected' : 'Optional'}
        />
      </div>
      <p className="mt-3 px-5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        {connected
          ? 'Press Calibrate speakers, then Change, and choose the phone as the microphone. You can then follow each step from your seat.'
          : 'A USB or interface mic works on its own. With your phone you can also follow each step from your seat.'}
      </p>
      <div className="mt-auto px-5 pb-5 pt-4">
        {/* Pairing turns Remote on, so the code shows only after the person asks. */}
        {pairOpen ? (
          <PairingSheet variant="pair" inline onClose={() => setPairOpen(false)} />
        ) : (
          <Button variant="secondary" onClick={() => setPairOpen(true)}>
            <QrCode className="h-4 w-4" aria-hidden="true" />
            {connected ? 'Pair another phone' : 'Pair phone'}
          </Button>
        )}
        <p className="nf-notice mt-4 flex items-start gap-2.5 px-3.5 py-2.5 text-[12px] leading-[18px]">
          <Wifi
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          />
          Direct connection. Nothing is uploaded.
        </p>
      </div>
    </section>
  )
}
