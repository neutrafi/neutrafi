import { useEffect, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { PairingSheet } from '@/components/remote/PairingSheet'
import * as api from '@/lib/api'
import type { RemoteDevice, RemoteStatus } from '@/types'

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function formatWhen(value: string | undefined): string {
  if (!value) return 'Never'
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  return date.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  })
}

/**
 * Settings › Remote devices.
 *
 * Remote is off by default. Turning it on starts the LAN listener and pins a
 * self-signed certificate; pairing is explicit and short-lived. The QR is
 * rendered client-side from the same URI the phone scans.
 */
export function RemoteDevices() {
  const [status, setStatus] = useState<RemoteStatus | null>(null)
  const [pairOpen, setPairOpen] = useState(false)
  const [devices, setDevices] = useState<RemoteDevice[]>([])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [forgetting, setForgetting] = useState<RemoteDevice | null>(null)

  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const [nextStatus, nextDevices] = await Promise.all([
          api.remoteStatus(),
          api.remoteDevicesList(),
        ])
        if (cancelled) return
        setStatus(nextStatus)
        setDevices(nextDevices.devices)
      } catch (loadError) {
        if (!cancelled) setError(errorMessage(loadError))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  const enabled = status?.enabled ?? false

  async function toggleEnabled(next: boolean) {
    setBusy(true)
    setError(null)
    try {
      const nextStatus = next ? await api.remoteEnable(true) : await api.remoteDisable(true)
      setStatus(nextStatus)
      const nextDevices = await api.remoteDevicesList()
      setDevices(nextDevices.devices)
    } catch (toggleError) {
      if (next) {
        // A failed start is shown by the status card beside the switch.
        setStatus(await api.remoteStatus().catch(() => status))
      } else {
        setError(errorMessage(toggleError))
      }
    } finally {
      setBusy(false)
    }
  }

  /** The sheet turns Remote on and may pair a phone, so re-read both lists. */
  async function closePairing() {
    setPairOpen(false)
    try {
      const [nextStatus, nextDevices] = await Promise.all([
        api.remoteStatus(),
        api.remoteDevicesList(),
      ])
      setStatus(nextStatus)
      setDevices(nextDevices.devices)
    } catch (refreshError) {
      setError(errorMessage(refreshError))
    }
  }

  async function revoke(id: string) {
    setBusy(true)
    setError(null)
    try {
      const nextDevices = await api.remoteDevicesRevoke(id)
      setDevices(nextDevices.devices)
    } catch (revokeError) {
      setError(errorMessage(revokeError))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex flex-col gap-4" data-testid="settings-remote">
      <section className="nf-card p-5" aria-labelledby="remote-enable-title">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="max-w-[560px]">
            <p className="nf-eyebrow">Remote</p>
            <h2 id="remote-enable-title" className="mt-1 text-[17px] font-semibold">
              Phone remote &amp; measurement mic
            </h2>
            <p className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
              Off by default. When on, your phone can control this computer and act as a measurement
              microphone over your home network. No account, no cloud, and no audio is sent to the
              phone.
            </p>
          </div>
          <label className="nf-tile flex items-center gap-3 !rounded-full py-1.5 pl-4 pr-1.5">
            <span className="text-[12px] font-medium">
              {enabled ? 'Remote is on' : 'Remote is off'}
            </span>
            <Switch
              checked={enabled}
              disabled={busy || status === null}
              onCheckedChange={(checked) => void toggleEnabled(checked)}
              aria-label="Remote"
            />
          </label>
        </div>

        {status?.error ? (
          <p
            role="alert"
            data-tone="warning"
            data-testid="remote-start-error"
            className="nf-notice mt-3 px-3.5 py-2.5 text-[12px] leading-[18px]"
          >
            {status.error}
          </p>
        ) : null}

        <details className="mt-4">
          <summary className="cursor-pointer select-none text-[11px] font-medium text-[var(--nf-accent-ink)] hover:underline">
            Details
          </summary>
          <dl className="mt-3 grid gap-2 font-mono text-[11px] text-[var(--nf-color-text-secondary)] sm:grid-cols-2">
            <div className="nf-tile !rounded-[14px] px-2.5 py-2">
              <dt className="text-[11px] uppercase tracking-[0.08em] text-[var(--nf-color-text-tertiary)]">
                Network
              </dt>
              <dd className="mt-0.5 break-all">
                {enabled && status?.host
                  ? `${status.host}:${status.port ?? 47931}${status.path ?? '/v1'}`
                  : 'LAN only · not listening'}
              </dd>
            </div>
            <div className="nf-tile !rounded-[14px] px-2.5 py-2">
              <dt className="text-[11px] uppercase tracking-[0.08em] text-[var(--nf-color-text-tertiary)]">
                Security fingerprint
              </dt>
              <dd className="mt-0.5 break-all">
                {enabled && status?.pin ? status.pin : 'Generated on first enable'}
              </dd>
            </div>
          </dl>

          <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            This computer listens on your local network only, announced as{' '}
            <span className="font-mono">_neutrafi._tcp</span>. The phone checks the fingerprint in
            the QR code before sending anything.
          </p>
        </details>
      </section>

      <section className="nf-card p-5" aria-labelledby="remote-pair-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Pairing</p>
            <h2 id="remote-pair-title" className="mt-1 text-[17px] font-semibold">
              Pair a phone
            </h2>
          </div>
          <span className="nf-meta">The code works once, for two minutes</span>
        </div>

        <div className="mt-3 flex flex-wrap items-center gap-3">
          <Button size="sm" onClick={() => setPairOpen(true)} disabled={busy}>
            Pair a phone
          </Button>
          <p className="max-w-[520px] text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            {enabled
              ? 'Open Neutrafi Remote on the phone, then scan the QR code, or type the six-digit code.'
              : 'Turns Remote on, then shows a one-use code to scan or type on the phone.'}
          </p>
        </div>

        {error ? (
          <p
            role="alert"
            data-tone="warning"
            className="nf-notice mt-3 px-3.5 py-2.5 text-[12px] leading-[18px]"
          >
            {error}
          </p>
        ) : null}
      </section>

      <section className="nf-card p-5" aria-labelledby="remote-devices-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Paired phones</p>
            <h2 id="remote-devices-title" className="mt-1 text-[17px] font-semibold">
              Devices
            </h2>
          </div>
          <span className="nf-meta">{devices.length} paired</span>
        </div>

        {devices.length === 0 ? (
          <p className="mt-3 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            No phones paired yet. A phone appears here after it completes pairing.
          </p>
        ) : (
          <ul className="mt-3 divide-y divide-[var(--nf-color-border-subtle)]">
            {devices.map((device) => (
              <li key={device.id} className="flex flex-wrap items-center gap-3 py-2.5">
                <div className="min-w-0 flex-1">
                  <p className="flex items-center gap-2 text-[13px] font-medium">
                    {device.label}
                    {device.connected && (
                      <span
                        data-testid={`device-connected-${device.id}`}
                        data-tone="live"
                        className="nf-badge !h-5 !gap-1.5 !px-2 !text-[10.5px]"
                      >
                        <span className="nf-badge-dot !h-1.5 !w-1.5" aria-hidden="true" />
                        Connected now
                      </span>
                    )}
                  </p>
                  <p className="mt-0.5 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                    Paired {formatWhen(device.pairedAt)} · Last seen {formatWhen(device.lastSeenAt)}
                  </p>
                </div>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onClick={() => setForgetting(device)}
                  aria-label={`Forget ${device.label}`}
                >
                  Forget
                </Button>
              </li>
            ))}
          </ul>
        )}
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          A forgotten phone must pair again before it can connect.
        </p>
      </section>
      {forgetting ? (
        <AccessibleDialog
          title={`Forget ${forgetting.label}?`}
          onClose={() => setForgetting(null)}
          testId="remote-forget-confirm"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button variant="secondary" onClick={() => setForgetting(null)} data-autofocus>
                Cancel
              </Button>
              <Button
                variant="destructive"
                onClick={() => {
                  const id = forgetting.id
                  setForgetting(null)
                  void revoke(id)
                }}
              >
                Forget phone
              </Button>
            </>
          }
        >
          <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            It must pair again before it can connect.
          </p>
        </AccessibleDialog>
      ) : null}
      {pairOpen ? <PairingSheet variant="pair" onClose={() => void closePairing()} /> : null}
    </div>
  )
}
