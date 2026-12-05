import { useEffect, useMemo, useRef } from 'react'
import { Check, CircleAlert, Loader2, QrCode, RefreshCw, Smartphone, Wifi } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { PhoneState } from '@/lib/survey'
import { cn } from '@/lib/utils'

const GRID = 25
const FINDERS: ReadonlyArray<[number, number]> = [
  [0, 0],
  [0, GRID - 7],
  [GRID - 7, 0],
]

function pseudo(seed: number): number {
  const value = Math.sin(seed * 12.9898 + 78.233) * 43758.5453
  return value - Math.floor(value)
}

function qrCells(): boolean[][] {
  const cells = Array.from({ length: GRID }, () => Array<boolean>(GRID).fill(false))
  for (let row = 0; row < GRID; row += 1) {
    for (let column = 0; column < GRID; column += 1) {
      let inFinder = false
      for (const [finderRow, finderColumn] of FINDERS) {
        if (
          row >= finderRow &&
          row < finderRow + 7 &&
          column >= finderColumn &&
          column < finderColumn + 7
        ) {
          inFinder = true
          const localRow = row - finderRow
          const localColumn = column - finderColumn
          const border = localRow === 0 || localRow === 6 || localColumn === 0 || localColumn === 6
          const core = localRow >= 2 && localRow <= 4 && localColumn >= 2 && localColumn <= 4
          cells[row][column] = border || core
          break
        }
      }
      if (!inFinder) cells[row][column] = pseudo(row * 97 + column * 13 + 7) > 0.5
    }
  }
  return cells
}

interface QrSheetProps {
  state: PhoneState
  code: string
  onPair: () => void
  onFail: () => void
  onClose: () => void
  onContinue: () => void
}

/**
 * "Continue on phone" sheet (S-CAL-ROOM-MAP / CAL-16). The QR grid is a mock
 * render — no pairing transport exists in this preview — but the waiting,
 * paired and failed states are all reachable.
 */
export function QrSheet({ state, code, onPair, onFail, onClose, onContinue }: QrSheetProps) {
  const cells = useMemo(() => qrCells(), [])
  const dialogRef = useRef<HTMLDivElement>(null)
  const previousFocus = useRef<HTMLElement | null>(null)

  useEffect(() => {
    previousFocus.current = document.activeElement as HTMLElement | null
    const first = dialogRef.current?.querySelector<HTMLElement>('button')
    first?.focus()
    return () => {
      previousFocus.current?.focus()
    }
  }, [])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onClose()
        return
      }
      if (event.key !== 'Tab') return
      const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
        'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])',
      )
      if (!focusable || focusable.length === 0) return
      const first = focusable[0]
      const last = focusable[focusable.length - 1]
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault()
        last.focus()
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault()
        first.focus()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [onClose])

  const status =
    state === 'paired'
      ? {
          icon: Check,
          color: 'var(--nf-color-feedback-live)',
          title: 'Pixel 8 connected',
          copy: 'The phone is guiding positions. The desktop map follows the same field model.',
          label: 'Paired',
        }
      : state === 'failed'
        ? {
            icon: CircleAlert,
            color: 'var(--nf-color-feedback-warning)',
            title: 'Couldn’t reach your phone',
            copy: 'The devices may be on different networks, or local network access is blocked.',
            label: 'Not connected',
          }
        : {
            icon: Loader2,
            color: 'var(--nf-accent-ink)',
            title: 'Waiting for your phone…',
            copy: 'Keep this sheet open. The code expires when the phone connects.',
            label: 'Waiting',
          }
  const StatusIcon = status.icon

  return (
    <div className="fixed inset-0 z-[var(--nf-z-dialog)] flex items-center justify-center p-4">
      <div
        className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
        onClick={onClose}
        aria-hidden="true"
      />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="phone-handoff-title"
        aria-describedby="phone-handoff-copy"
        data-testid="phone-handoff-sheet"
        className="nf-dialog relative z-10 w-full max-w-[620px] p-6 animate-nf-rise-in"
      >
        <div className="flex items-start gap-2">
          <QrCode className="mt-0.5 h-5 w-5 text-[var(--nf-accent-ink)]" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <h2 id="phone-handoff-title" className="text-[17px] font-semibold leading-6">
              Continue on phone
            </h2>
            <p
              id="phone-handoff-copy"
              className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
            >
              Use the phone as the measurement microphone. Both devices stay on the local network.
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close phone hand-off"
            className="nf-control inline-flex h-7 w-7 items-center justify-center rounded-full text-[15px] leading-none text-[var(--nf-color-text-secondary)] hover:text-foreground"
          >
            <span aria-hidden="true">×</span>
          </button>
        </div>

        <div className="mt-4 flex flex-col gap-4 sm:flex-row">
          <div className="relative shrink-0 self-start rounded-panel border border-[var(--nf-glass-rim)] bg-white p-2.5 shadow-[var(--nf-shadow-1)]">
            <svg
              viewBox={`0 0 ${GRID} ${GRID}`}
              width="156"
              height="156"
              role="img"
              aria-label="Mock pairing QR code"
              className="block"
              shapeRendering="crispEdges"
            >
              <rect width={GRID} height={GRID} fill="#FFFFFF" />
              {cells.map((row, rowIndex) =>
                row.map((dark, columnIndex) =>
                  dark ? (
                    <rect
                      key={`${rowIndex}-${columnIndex}`}
                      x={columnIndex}
                      y={rowIndex}
                      width="1"
                      height="1"
                      fill="#000000"
                    />
                  ) : null,
                ),
              )}
            </svg>
            {state !== 'waiting' && (
              <span
                className="absolute -bottom-2 -right-2 flex h-7 w-7 items-center justify-center rounded-full border-2 border-[var(--nf-color-surface-overlay)]"
                style={{ background: status.color }}
              >
                <StatusIcon className="h-3.5 w-3.5 text-white" aria-hidden="true" />
              </span>
            )}
          </div>

          <div className="min-w-0 flex-1">
            <p className="nf-eyebrow">Pairing code</p>
            <p className="font-mono text-[30px] font-semibold leading-9 tabular-nums">{code}</p>
            <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              Open Neutrafi on your phone, then choose <strong>Pair with desktop</strong>.
            </p>
            <ol className="mt-3 space-y-1.5">
              {[
                'On the phone: Calibrate → Pair with desktop',
                'Type the pairing code, or scan the QR',
                'Point the phone at the seat and keep it still',
              ].map((step, index) => (
                <li key={step} className="flex items-center gap-2.5 text-[12px] leading-4">
                  <span className="nf-step-badge" data-state="todo">
                    {index + 1}
                  </span>
                  <span className="text-[var(--nf-color-text-secondary)]">{step}</span>
                </li>
              ))}
            </ol>
          </div>
        </div>

        <div className="nf-tile mt-4 flex items-start gap-2.5 !rounded-[14px] px-3.5 py-2.5">
          <Wifi
            className="mt-0.5 h-4 w-4 text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          />
          <div className="min-w-0">
            <p className="text-[12px] font-semibold">Local network only · Studio Wi-Fi</p>
            <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              Nothing is uploaded. If the devices are on different networks, pairing will fail.
            </p>
          </div>
          <span className="nf-badge ml-auto !h-5 shrink-0 !px-2 !text-[10.5px]" data-tone="live">
            No cloud
          </span>
        </div>

        <div className="mt-4 flex flex-wrap items-start justify-between gap-3 border-t border-[var(--nf-color-border-subtle)] pt-3">
          <div className="flex items-start gap-2">
            <StatusIcon
              className={cn('mt-0.5 h-4 w-4', state === 'waiting' && 'animate-spin')}
              style={{ color: status.color }}
              aria-hidden="true"
            />
            <div>
              <p className="text-[12px] font-semibold">{status.title}</p>
              <p
                className="max-w-[360px] text-[11px] leading-4"
                style={{
                  color: state === 'failed' ? status.color : 'var(--nf-color-text-tertiary)',
                }}
              >
                {status.copy}
              </p>
            </div>
          </div>
          <span
            className="nf-badge !text-[11px]"
            style={{ ['--nf-badge-tone' as string]: status.color }}
          >
            <span className="nf-badge-dot" aria-hidden="true" />
            {status.label}
          </span>
        </div>

        <div className="mt-3 flex flex-wrap items-center justify-end gap-2">
          {state === 'waiting' && (
            <>
              <Button variant="ghost" size="sm" onClick={onClose}>
                Cancel
              </Button>
              <Button variant="secondary" size="sm" onClick={onFail}>
                Simulate failure
              </Button>
              <Button size="sm" onClick={onPair}>
                <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
                Simulate pairing
              </Button>
            </>
          )}
          {state === 'paired' && (
            <>
              <Button variant="ghost" size="sm" onClick={onClose}>
                Disconnect
              </Button>
              <Button size="sm" onClick={onContinue}>
                Continue on desktop
              </Button>
            </>
          )}
          {state === 'failed' && (
            <>
              <Button variant="secondary" size="sm" onClick={onClose}>
                Use desktop mic
              </Button>
              <Button size="sm" onClick={onPair}>
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                Try again
              </Button>
            </>
          )}
        </div>
      </div>
    </div>
  )
}
