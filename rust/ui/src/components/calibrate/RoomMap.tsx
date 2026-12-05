import { Map as MapIcon } from 'lucide-react'
import type { SurveyPoint } from '@/lib/survey'
import { cn } from '@/lib/utils'

export interface HeatZone {
  x: number
  y: number
  radius: number
}

interface RoomMapProps {
  points: SurveyPoint[]
  suggested?: SurveyPoint | null
  heat?: HeatZone[]
  compact?: boolean
  className?: string
  ariaLabel?: string
}

const ROOM_WIDTH = 5.2
const ROOM_DEPTH = 3.6
const VIEW_W = 560
const VIEW_H = 380
const PAD = { left: 46, right: 28, top: 26, bottom: 32 }
const PLOT_W = VIEW_W - PAD.left - PAD.right
const PLOT_H = VIEW_H - PAD.top - PAD.bottom

function sx(x: number): number {
  return PAD.left + (x / ROOM_WIDTH) * PLOT_W
}

function sy(y: number): number {
  return PAD.top + (y / ROOM_DEPTH) * PLOT_H
}

/**
 * Top-down room map (decision 6). Uncertainty uses opacity steps rather than
 * hue alone. The SVG is an `img` with a hidden text alternative listing every
 * point, so screen readers get the same information as the drawing.
 */
export function RoomMap({
  points,
  suggested = null,
  heat = [],
  compact = false,
  className,
  ariaLabel = 'Top-down room map with sample points',
}: RoomMapProps) {
  const captured = points.filter((point) => point.captured)
  const skipped = points.filter((point) => point.skipped)
  const activeCount = captured.filter((point) => point.active).length
  const description = [
    `Room ${ROOM_WIDTH} by ${ROOM_DEPTH} metres.`,
    `${captured.length} captured, ${skipped.length} skipped, ${activeCount} active points.`,
    suggested ? `Next suggested point: ${suggested.note ?? `point ${suggested.label}`}.` : '',
    ...captured.map(
      (point) =>
        `Point ${point.label}: ${point.note ?? 'sample'}${point.active ? '' : ', excluded'}.`,
    ),
  ]
    .filter(Boolean)
    .join(' ')

  return (
    <figure className={cn('m-0 flex min-w-0 flex-col', className)}>
      <svg
        viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
        role="img"
        aria-label={ariaLabel}
        className={cn('block w-full', compact ? 'max-h-[190px]' : 'max-h-[350px]')}
      >
        <title>{description}</title>
        <defs>
          <pattern id="room-grid" width="24" height="24" patternUnits="userSpaceOnUse">
            <path
              d="M 24 0 L 0 0 0 24"
              fill="none"
              stroke="var(--nf-color-border-subtle)"
              strokeWidth="0.7"
            />
          </pattern>
          <marker
            id="seat-arrow"
            viewBox="0 0 8 8"
            refX="4"
            refY="4"
            markerWidth="5"
            markerHeight="5"
            orient="auto"
          >
            <path d="M0,0 L8,4 L0,8 z" fill="var(--nf-color-text-tertiary)" />
          </marker>
        </defs>

        <rect
          x={PAD.left}
          y={PAD.top}
          width={PLOT_W}
          height={PLOT_H}
          rx="16"
          fill="var(--nf-color-surface-sunken)"
          stroke="var(--nf-color-border-subtle)"
        />
        <rect
          x={PAD.left}
          y={PAD.top}
          width={PLOT_W}
          height={PLOT_H}
          rx="16"
          fill="url(#room-grid)"
          opacity="0.7"
        />

        {heat.map((zone, index) => (
          <g key={`heat-${index}`} aria-hidden="true">
            <circle
              cx={sx(zone.x)}
              cy={sy(zone.y)}
              r={(zone.radius / ROOM_WIDTH) * PLOT_W * 1.5}
              fill="var(--nf-color-feedback-warning)"
              opacity="0.08"
            />
            <circle
              cx={sx(zone.x)}
              cy={sy(zone.y)}
              r={(zone.radius / ROOM_WIDTH) * PLOT_W}
              fill="var(--nf-color-feedback-warning)"
              opacity="0.14"
            />
            <circle
              cx={sx(zone.x)}
              cy={sy(zone.y)}
              r={(zone.radius / ROOM_WIDTH) * PLOT_W * 0.55}
              fill="var(--nf-color-feedback-warning)"
              opacity="0.22"
            />
          </g>
        ))}

        {/* Speaker wall */}
        <g aria-hidden="true">
          <rect
            x={sx(0.75)}
            y={sy(0.12)}
            width={sx(1.75) - sx(0.75)}
            height="16"
            rx="8"
            fill="var(--nf-color-text-secondary)"
          />
          <rect
            x={sx(3.45)}
            y={sy(0.12)}
            width={sx(4.45) - sx(3.45)}
            height="16"
            rx="8"
            fill="var(--nf-color-text-secondary)"
          />
          <text
            x={sx(0.75) - 8}
            y={sy(0.12) + 12}
            textAnchor="end"
            fontSize="10"
            fontFamily="var(--nf-font-mono)"
            fill="var(--nf-color-text-secondary)"
          >
            L
          </text>
          <text
            x={sx(4.45) + 8}
            y={sy(0.12) + 12}
            fontSize="10"
            fontFamily="var(--nf-font-mono)"
            fill="var(--nf-color-text-secondary)"
          >
            R
          </text>
          <text
            x={VIEW_W / 2}
            y={PAD.top - 8}
            textAnchor="middle"
            fontSize="10"
            fontFamily="var(--nf-font-mono)"
            fill="var(--nf-color-text-tertiary)"
          >
            {ROOM_WIDTH.toFixed(1)} × {ROOM_DEPTH.toFixed(1)} m · 2 speakers
          </text>
        </g>

        {/* Seat */}
        <g aria-hidden="true">
          <rect
            x={sx(2.7)}
            y={sy(2.48)}
            width={sx(3.3) - sx(2.7)}
            height={sy(3.02) - sy(2.48)}
            rx="5"
            fill="none"
            stroke="var(--nf-color-border-strong)"
            strokeWidth="1.2"
            strokeDasharray="4 4"
          />
          <text
            x={sx(3.0)}
            y={sy(3.02) + 12}
            textAnchor="middle"
            fontSize="10"
            fontFamily="var(--nf-font-mono)"
            fill="var(--nf-color-text-tertiary)"
          >
            seat
          </text>
        </g>

        {/* Captured points */}
        {captured.map((point) => {
          const x = sx(point.x)
          const y = sy(point.y)
          return (
            <g key={point.id} aria-hidden="true">
              <circle
                cx={x}
                cy={y}
                r="9"
                fill={point.active ? 'var(--accent)' : 'var(--nf-color-surface-base)'}
                stroke={point.active ? 'var(--accent)' : 'var(--nf-color-border-strong)'}
                strokeWidth="1.6"
                style={point.active ? { filter: 'drop-shadow(0 0 5px var(--nf-glow))' } : undefined}
              />
              <text
                x={x}
                y={y + 3}
                textAnchor="middle"
                fontSize="10"
                fontFamily="var(--nf-font-mono)"
                fontWeight="600"
                fill={point.active ? 'var(--accent-fg)' : 'var(--nf-color-text-secondary)'}
              >
                {point.label}
              </text>
              {!point.active && (
                <path
                  d={`M ${x - 5} ${y + 5} L ${x + 5} ${y - 5}`}
                  stroke="var(--nf-color-feedback-danger)"
                  strokeWidth="1.5"
                />
              )}
            </g>
          )
        })}

        {/* Skipped points stay hollow */}
        {skipped.map((point) => (
          <g key={point.id} aria-hidden="true">
            <circle
              cx={sx(point.x)}
              cy={sy(point.y)}
              r="7"
              fill="none"
              stroke="var(--nf-color-text-tertiary)"
              strokeWidth="1.2"
              strokeDasharray="2 3"
            />
          </g>
        ))}

        {/* Suggested point */}
        {suggested && (
          <g aria-hidden="true">
            <circle
              cx={sx(suggested.x)}
              cy={sy(suggested.y)}
              r="13"
              fill="none"
              stroke="var(--accent)"
              strokeWidth="1.4"
              strokeDasharray="4 3"
            />
            <circle
              cx={sx(suggested.x)}
              cy={sy(suggested.y)}
              r="6"
              fill="var(--accent)"
              opacity="0.28"
            />
            <line
              x1={sx(suggested.x)}
              y1={sy(suggested.y)}
              x2={sx(suggested.x)}
              y2={sy(suggested.y) - 27}
              stroke="var(--accent)"
              strokeWidth="1.2"
              markerEnd="url(#seat-arrow)"
            />
            <text
              x={sx(suggested.x)}
              y={sy(suggested.y) - 34}
              textAnchor="middle"
              fontSize="10"
              fontFamily="var(--nf-font-mono)"
              fontWeight="600"
              fill="var(--nf-accent-ink)"
            >
              next
            </text>
          </g>
        )}

        <g aria-hidden="true">
          <text
            x={PAD.left}
            y={VIEW_H - 8}
            fontSize="10"
            fontFamily="var(--nf-font-mono)"
            fill="var(--nf-color-text-tertiary)"
          >
            heat = predicted field uncertainty, not loudness
          </text>
        </g>
      </svg>

      <ul className="sr-only" aria-label="Room map point list">
        {points
          .filter((point) => point.captured || point.skipped)
          .map((point) => (
            <li key={point.id}>
              {point.skipped
                ? `Point ${point.label} skipped.`
                : `Point ${point.label} captured${point.active ? '' : ', excluded'}.`}
            </li>
          ))}
        {suggested && (
          <li>Next suggested point: {suggested.note ?? `point ${suggested.label}`}.</li>
        )}
      </ul>

      <figcaption className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
        <span className="inline-flex items-center gap-1">
          <span
            className="h-2 w-2 rounded-full bg-[var(--accent)] shadow-[0_0_5px_var(--nf-glow)]"
            aria-hidden="true"
          />
          captured
        </span>
        <span className="inline-flex items-center gap-1">
          <span
            className="h-2 w-2 rounded-full border border-dashed border-[var(--accent)]"
            aria-hidden="true"
          />
          suggested
        </span>
        <span className="inline-flex items-center gap-1">
          <span
            className="h-2 w-2 rounded-full border border-dashed border-[var(--nf-color-text-tertiary)]"
            aria-hidden="true"
          />
          skipped
        </span>
        <span className="inline-flex items-center gap-1">
          <span
            className="h-2 w-2 rounded-sm bg-[var(--nf-color-feedback-warning)] opacity-30"
            aria-hidden="true"
          />
          high uncertainty
        </span>
        {!compact && (
          <span className="ml-auto inline-flex items-center gap-1">
            <MapIcon className="h-3 w-3" aria-hidden="true" />
            plan view
          </span>
        )}
      </figcaption>
    </figure>
  )
}
