import { useEffect, useState } from 'react'
import QRCode from 'qrcode'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import * as api from '@/lib/api'
import type { RemoteDevice, RemotePairing, RemoteStatus } from '@/types'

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

function formatRemaining(seconds: number): string {
  const safe = Math.max(0, seconds)
  return `${Math.floor(safe / 60)}:${String(safe % 60).padStart(2, '0')}`
}

function formatCode(code: string): string {
  return `${code.slice(0, 3)} ${code.slice(3)}`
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
  const [pairing, setPairing] = useState<RemotePairing | null>(null)
  const [devices, setDevices] = useState<RemoteDevice[]>([])
  const [qr, setQr] = useState<{ uri: string; svg?: string; failed?: boolean } | null>(null)
  const [now, setNow] = useState(() => Date.now())
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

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
        setPairing(nextStatus.pairing ?? null)
        setDevices(nextDevices.devices)
      } catch (loadError) {
        if (!cancelled) setError(errorMessage(loadError))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  const remaining = pairing ? Math.ceil((pairing.expiresAtMs - now) / 1_000) : 0
  const activePairing = pairing && remaining > 0 ? pairing : null

  useEffect(() => {
    if (!activePairing) return
    const timer = window.setInterval(() => setNow(Date.now()), 1_000)
    return () => window.clearInterval(timer)
  }, [activePairing])

  useEffect(() => {
    if (!pairing) return
    let cancelled = false
    void QRCode.toString(pairing.uri, {
      type: 'svg',
      margin: 1,
      width: 176,
      color: { dark: '#121413', light: '#ffffff' },
    })
      .then((svg) => {
        if (!cancelled) setQr({ uri: pairing.uri, svg })
      })
      .catch(() => {
        if (!cancelled) setQr({ uri: pairing.uri, failed: true })
      })
    return () => {
      cancelled = true
    }
  }, [pairing])

  const enabled = status?.enabled ?? false

  async function toggleEnabled(next: boolean) {
    setBusy(true)
    setError(null)
    try {
      const nextStatus = next ? await api.remoteEnable() : await api.remoteDisable()
      setStatus(nextStatus)
      setPairing(nextStatus.pairing ?? null)
      const nextDevices = await api.remoteDevicesList()
      setDevices(nextDevices.devices)
    } catch (toggleError) {
      setError(errorMessage(toggleError))
    } finally {
      setBusy(false)
    }
  }

  async function startPairing() {
    setBusy(true)
    setError(null)
    try {
      const nextPairing = await api.remotePairingStart()
      setPairing(nextPairing)
      setNow(Date.now())
      setStatus((current) => (current ? { ...current, pairing: nextPairing } : current))
    } catch (pairingError) {
      setError(errorMessage(pairingError))
    } finally {
      setBusy(false)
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
              Off by default. When on, this Mac listens only on your local network with a pinned
              certificate. There is no account, cloud relay or telemetry, and no desktop audio is
              sent to the phone.
            </p>
          </div>
          <label className="flex items-center gap-2 rounded-control border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-3 py-2">
            <span className="text-[12px] font-medium">
              {enabled ? 'Remote is on' : 'Remote is off'}
            </span>
            <Switch
              checked={enabled}
              disabled={busy || status === null}
              onCheckedChange={(checked) => void toggleEnabled(checked)}
              aria-label="Enable Remote"
            />
          </label>
        </div>

        <dl className="mt-4 grid gap-2 font-mono text-[10px] text-[var(--nf-color-text-secondary)] sm:grid-cols-2">
          <div className="rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-2.5 py-2">
            <dt className="text-[9px] uppercase tracking-[0.08em] text-[var(--nf-color-text-tertiary)]">
              Network
            </dt>
            <dd className="mt-0.5 break-all">
              {enabled && status?.host
                ? `${status.host}:${status.port ?? 47931}${status.path ?? '/v1'}`
                : 'LAN only · not listening'}
            </dd>
          </div>
          <div className="rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-2.5 py-2">
            <dt className="text-[9px] uppercase tracking-[0.08em] text-[var(--nf-color-text-tertiary)]">
              Certificate pin
            </dt>
            <dd className="mt-0.5 break-all">
              {enabled && status?.pin ? status.pin : 'Generated on first enable'}
            </dd>
          </div>
        </dl>

        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Discovery uses mDNS <span className="font-mono">_neutrafi._tcp</span>. The phone
          verifies the certificate fingerprint from the QR code before sending anything.
        </p>
      </section>

      <section className="nf-card p-5" aria-labelledby="remote-pair-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Pairing</p>
            <h2 id="remote-pair-title" className="mt-1 text-[17px] font-semibold">
              Pair a phone
            </h2>
          </div>
          <span className="nf-meta">One code · one use · two minutes</span>
        </div>

        {!enabled ? (
          <p className="mt-3 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            Turn Remote on to show a pairing code.
          </p>
        ) : activePairing ? (
          <div className="mt-4 grid gap-4 sm:grid-cols-[auto_minmax(0,1fr)]">
            <div
              className="flex h-[196px] w-[196px] items-center justify-center rounded-panel border border-[var(--nf-color-border-subtle)] bg-white p-2"
              data-testid="remote-qr"
              aria-label="QR code for pairing the phone"
            >
              {qr?.uri === activePairing.uri && qr.svg ? (
                <div
                  className="h-full w-full [&>svg]:h-full [&>svg]:w-full"
                  // Generated locally by qrcode; the URI is the server's own pairing URI.
                  dangerouslySetInnerHTML={{ __html: qr.svg }}
                />
              ) : qr?.uri === activePairing.uri && qr.failed ? (
                <span className="px-3 text-center font-mono text-[10px] text-black">
                  QR rendering unavailable. Use the six-digit code.
                </span>
              ) : (
                <span className="font-mono text-[10px] text-black/60">Rendering QR…</span>
              )}
            </div>
            <div className="min-w-0">
              <p className="text-[11px] font-medium text-[var(--nf-color-text-secondary)]">
                Scan the code on your phone, or enter
              </p>
              <p
                className="mt-1 font-mono text-[30px] font-semibold tracking-[0.08em] tabular-nums"
                data-testid="remote-pairing-code"
              >
                {formatCode(activePairing.code)}
              </p>
              <p
                className="mt-1 text-[11px] text-[var(--nf-color-text-secondary)]"
                aria-live="polite"
                data-testid="remote-pairing-countdown"
              >
                Expires in{' '}
                <span className="font-mono tabular-nums">{formatRemaining(remaining)}</span>
              </p>
              <p className="mt-3 max-w-[360px] text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Same Wi-Fi only. No cloud. The code works once; generate a new one to cancel the
                previous QR and code.
              </p>
              <div className="mt-3 flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={busy}
                  onClick={() => void startPairing()}
                >
                  New code
                </Button>
                <Button variant="ghost" size="sm" onClick={() => setPairing(null)}>
                  Hide
                </Button>
              </div>
            </div>
          </div>
        ) : (
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <Button size="sm" disabled={busy} onClick={() => void startPairing()}>
              Pair a phone
            </Button>
            <p className="max-w-[520px] text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              Open Neutrafi Remote on the phone, then scan the QR. Manual entry uses the same
              six-digit code.
            </p>
          </div>
        )}

        {error ? (
          <p
            role="alert"
            className="mt-3 rounded-field border border-[var(--nf-color-feedback-warning)] px-2.5 py-2 text-[11px] text-[var(--nf-color-feedback-warning)]"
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
                  <p className="flex items-center gap-2 text-[12px] font-medium">
                    {device.label}
                    {device.connected && (
                      <span
                        data-testid={`device-connected-${device.id}`}
                        className="rounded-control bg-[var(--nf-color-feedback-live-surface)] px-1.5 py-0.5 font-mono text-[9px] font-normal uppercase tracking-wide text-[var(--nf-color-feedback-live)]"
                      >
                        Connected now
                      </span>
                    )}
                  </p>
                  <p className="mt-0.5 font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
                    Paired {formatWhen(device.pairedAt)} · Last seen {formatWhen(device.lastSeenAt)}
                  </p>
                </div>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onClick={() => void revoke(device.id)}
                  aria-label={`Forget ${device.label}`}
                >
                  Forget
                </Button>
              </li>
            ))}
          </ul>
        )}
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Forgetting removes the pairing token on both sides the next time the phone connects. A
          forgotten phone must pair again and re-verify the certificate pin.
        </p>
      </section>
    </div>
  )
}
