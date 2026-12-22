import { useId } from 'react'
import type { SurveyArea, SurveyPoint } from '@/lib/survey'
import type { TrackingState } from '@/lib/trackingApi'
import { RING_RADIUS_M } from '@/lib/autoCapture'
import { cn } from '@/lib/utils'

interface HeatZone {
  x: number
  y: number
  radius: number
}

/** The live "You" dot in room-map metres (positions guide only). */
export interface MapDot {
  x: number
  y: number
  uncertaintyM: number
  tracking: TrackingState
  still: boolean
}

interface RoomMapProps {
  points: SurveyPoint[]
  suggested?: SurveyPoint | null
  heat?: HeatZone[]
  compact?: boolean
  className?: string
  ariaLabel?: string
  /** Zoom to this listening area and outline it; without it the whole room shows. */
  area?: SurveyArea
  /** The live dot, when locating runs. */
  dot?: MapDot | null
  /** Number every spot (no live locating): spots still to do stay visible. */
  numbered?: boolean
  /** How many spots after the next one to draw; live locating guides one ring at a time. */
  upcoming?: number
  legend?: boolean
}

const ROOM_WIDTH = 5.2
const ROOM_DEPTH = 3.6
/** Speaker centres on the map, symmetric about the seat at x 3.0 m. */
export const MAP_SPEAKERS = { left: { x: 1.7, y: 0.5 }, right: { x: 4.3, y: 0.5 } } as const
const VIEW_W = 560
const VIEW_H = 380
const PAD = 12
const PLOT_W = VIEW_W - 2 * PAD
const PLOT_H = VIEW_H - 2 * PAD

/** The part of the room on view, in metres, at the plot's aspect ratio. */
function viewport(points: SurveyPoint[], area: SurveyArea | undefined) {
  let x0 = 0
  let y0 = 0
  let w = ROOM_WIDTH
  let h = ROOM_DEPTH
  if (area && points.length > 0) {
    const pad = area === 'seat' ? 0.6 : 0.4
    const xs = points.map((point) => point.x)
    const ys = points.map((point) => point.y)
    x0 = Math.min(...xs) - pad
    y0 = Math.min(...ys) - pad
    w = Math.max(...xs) + pad - x0
    h = Math.max(...ys) + pad - y0
  }
  const aspect = PLOT_W / PLOT_H
  if (w / h < aspect) {
    x0 -= (h * aspect - w) / 2
    w = h * aspect
  } else {
    y0 -= (w / aspect - h) / 2
    h = w / aspect
  }
  return { x0, y0, w, h, scale: PLOT_W / w }
}

/**
 * Top-down room map (decision 6, board 2). The area and measure steps zoom
 * it to the listening area: speakers off the view sit on its top edge, rings
 * mark the spots and the live dot shows the mic. The SVG is an `img` with a
 * hidden text alternative listing every point.
 */
export function RoomMap({
  points,
  suggested = null,
  heat = [],
  compact = false,
  className,
  ariaLabel = 'Top-down room map with spots',
  area,
  dot = null,
  numbered = false,
  upcoming = Infinity,
  legend = true,
}: RoomMapProps) {
  const clipId = `room-clip-${useId().replace(/:/g, '')}`
  const view = viewport(points, area)
  const s = view.scale
  const sx = (x: number) => PAD + (x - view.x0) * s
  const sy = (y: number) => PAD + (y - view.y0) * s
  const ringR = Math.max(9, RING_RADIUS_M * s)
  const seat = points[0] ?? null

  const captured = points.filter((point) => point.captured)
  const skipped = points.filter((point) => point.skipped)
  const todo = points
    .filter((point) => !point.captured && !point.skipped && point.id !== suggested?.id)
    .slice(0, upcoming)
  const activeCount = captured.filter((point) => point.active).length
  const description = [
    `Room ${ROOM_WIDTH} by ${ROOM_DEPTH} metres.`,
    `${captured.length} captured, ${skipped.length} skipped, ${activeCount} active points.`,
    suggested ? `Next suggested point: ${suggested.note ?? `point ${suggested.label}`}.` : '',
    dot ? (dot.tracking === 'ok' ? 'Your mic is shown live.' : 'Your mic is not located.') : '',
    ...captured.map(
      (point) =>
        `Point ${point.label}: ${point.note ?? 'sample'}${point.active ? '' : ', excluded'}.`,
    ),
  ]
    .filter(Boolean)
    .join(' ')

  const speakers = (['left', 'right'] as const).map((side) => ({
    label: side === 'left' ? 'L' : 'R',
    cx: Math.min(PAD + PLOT_W - 16, Math.max(PAD + 16, sx(MAP_SPEAKERS[side].x))),
    cy: Math.max(PAD + 16, sy(MAP_SPEAKERS[side].y)),
  }))
  const gridLines: number[] = []
  for (let metre = 0.5; metre < Math.max(ROOM_WIDTH, ROOM_DEPTH); metre += 0.5) {
    gridLines.push(metre)
  }

  const number = (point: SurveyPoint, above: boolean, next: boolean) =>
    numbered && (
      <text
        x={sx(point.x)}
        y={above ? sy(point.y) - 11 : sy(point.y) + 4}
        textAnchor="middle"
        fontSize="11"
        fontWeight="700"
        fontFamily="var(--nf-font-mono)"
        fill={next ? 'var(--nf-accent-ink)' : 'var(--nf-color-text-secondary)'}
      >
        {point.label}
      </text>
    )

  return (
    <figure className={cn('m-0 flex min-w-0 flex-col', className)}>
      <svg
        viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
        role="img"
        aria-label={ariaLabel}
        className={cn('block w-full', compact ? 'max-h-[220px]' : 'max-h-[350px]')}
      >
        <title>{description}</title>
        <defs>
          <clipPath id={clipId}>
            <rect x={PAD} y={PAD} width={PLOT_W} height={PLOT_H} rx="16" />
          </clipPath>
        </defs>

        <rect
          x={PAD}
          y={PAD}
          width={PLOT_W}
          height={PLOT_H}
          rx="16"
          fill="var(--nf-color-surface-sunken)"
          stroke="var(--nf-color-border-subtle)"
        />

        <g clipPath={`url(#${clipId})`} aria-hidden="true">
          <rect
            x={sx(0)}
            y={sy(0)}
            width={ROOM_WIDTH * s}
            height={ROOM_DEPTH * s}
            rx="10"
            fill="none"
            stroke="var(--nf-color-border-strong)"
            strokeWidth="1.5"
          />
          {gridLines
            .filter((metre) => metre < ROOM_WIDTH)
            .map((metre) => (
              <line
                key={`gx-${metre}`}
                x1={sx(metre)}
                y1={sy(0)}
                x2={sx(metre)}
                y2={sy(ROOM_DEPTH)}
                stroke="var(--nf-color-border-subtle)"
                strokeWidth="0.7"
              />
            ))}
          {gridLines
            .filter((metre) => metre < ROOM_DEPTH)
            .map((metre) => (
              <line
                key={`gy-${metre}`}
                x1={sx(0)}
                y1={sy(metre)}
                x2={sx(ROOM_WIDTH)}
                y2={sy(metre)}
                stroke="var(--nf-color-border-subtle)"
                strokeWidth="0.7"
              />
            ))}

          {heat.map((zone, index) => (
            <g key={`heat-${index}`}>
              {[
                [1.5, 0.08],
                [1, 0.14],
                [0.55, 0.22],
              ].map(([size, opacity]) => (
                <circle
                  key={size}
                  cx={sx(zone.x)}
                  cy={sy(zone.y)}
                  r={zone.radius * s * size}
                  fill="var(--nf-color-feedback-warning)"
                  opacity={opacity}
                />
              ))}
            </g>
          ))}

          {/* Listening area */}
          {seat && area === 'seat' && (
            <g>
              <rect
                x={sx(seat.x - 0.35)}
                y={sy(seat.y + 0.2)}
                width={0.7 * s}
                height={0.5 * s}
                rx="8"
                fill="var(--nf-color-border-subtle)"
              />
              <circle
                cx={sx(seat.x)}
                cy={sy(seat.y)}
                r={0.45 * s}
                fill="none"
                stroke="var(--nf-color-border-strong)"
                strokeWidth="1.2"
                strokeDasharray="5 5"
              />
            </g>
          )}
          {seat && area === 'sofa' && (
            <g>
              <rect
                x={sx(seat.x - 1.3)}
                y={sy(seat.y + 0.15)}
                width={2.6 * s}
                height={0.55 * s}
                rx="10"
                fill="var(--nf-color-border-subtle)"
              />
              <rect
                x={sx(Math.min(...points.map((point) => point.x)) - 0.2)}
                y={sy(Math.min(...points.map((point) => point.y)) - 0.2)}
                width={
                  (Math.max(...points.map((point) => point.x)) -
                    Math.min(...points.map((point) => point.x)) +
                    0.4) *
                  s
                }
                height={
                  (Math.max(...points.map((point) => point.y)) -
                    Math.min(...points.map((point) => point.y)) +
                    0.4) *
                  s
                }
                rx="18"
                fill="none"
                stroke="var(--nf-color-border-strong)"
                strokeWidth="1.2"
                strokeDasharray="5 5"
              />
            </g>
          )}
          {/* A number already marks the seat, and this would cover it. */}
          {seat && !numbered && (
            <rect
              x={sx(seat.x) - 4}
              y={sy(seat.y) - 4}
              width="8"
              height="8"
              rx="2"
              fill="var(--nf-color-text-tertiary)"
            />
          )}

          {/* Coverage of the measured spots */}
          {captured
            .filter((point) => point.active)
            .map((point) => (
              <circle
                key={`cover-${point.id}`}
                cx={sx(point.x)}
                cy={sy(point.y)}
                r={0.16 * s}
                fill="var(--accent)"
                opacity="0.14"
              />
            ))}

          {todo.map((point) => (
            <g key={point.id}>
              <circle
                cx={sx(point.x)}
                cy={sy(point.y)}
                r={ringR}
                fill="none"
                stroke="var(--nf-color-text-tertiary)"
                strokeWidth="1.5"
              />
              {number(point, false, false)}
            </g>
          ))}

          {skipped.map((point) => (
            <circle
              key={point.id}
              cx={sx(point.x)}
              cy={sy(point.y)}
              r="7"
              fill="none"
              stroke="var(--nf-color-text-tertiary)"
              strokeWidth="1.2"
              strokeDasharray="2 3"
            />
          ))}

          {captured.map((point) => {
            const x = sx(point.x)
            const y = sy(point.y)
            return (
              <g key={point.id}>
                <circle
                  cx={x}
                  cy={y}
                  r="6"
                  fill={point.active ? 'var(--accent)' : 'var(--nf-color-surface-base)'}
                  stroke={point.active ? 'white' : 'var(--nf-color-border-strong)'}
                  strokeWidth="1.5"
                  style={
                    point.active ? { filter: 'drop-shadow(0 0 5px var(--nf-glow))' } : undefined
                  }
                />
                {!point.active && (
                  <path
                    d={`M ${x - 5} ${y + 5} L ${x + 5} ${y - 5}`}
                    stroke="var(--nf-color-feedback-danger)"
                    strokeWidth="1.5"
                  />
                )}
                {number(point, true, false)}
              </g>
            )
          })}

          {suggested && (
            <g data-testid="map-next-ring">
              <circle
                cx={sx(suggested.x)}
                cy={sy(suggested.y)}
                r={ringR + 7}
                fill="var(--accent)"
                opacity="0.15"
              />
              <circle
                cx={sx(suggested.x)}
                cy={sy(suggested.y)}
                r={ringR}
                fill="none"
                stroke="var(--accent)"
                strokeWidth="2.5"
                style={{ filter: 'drop-shadow(0 0 6px var(--nf-glow))' }}
              />
              {number(suggested, false, true)}
            </g>
          )}

          {dot && (
            <g data-testid="map-you" data-tracking={dot.tracking} data-still={dot.still}>
              <circle
                cx={sx(dot.x)}
                cy={sy(dot.y)}
                r={Math.max(10, dot.uncertaintyM * s)}
                fill={
                  dot.tracking === 'lost'
                    ? 'var(--nf-color-feedback-warning)'
                    : 'var(--nf-color-text-primary)'
                }
                fillOpacity={dot.tracking === 'lost' ? 0.12 : 0.08}
                stroke={
                  dot.tracking === 'lost'
                    ? 'var(--nf-color-feedback-warning)'
                    : 'var(--nf-color-text-secondary)'
                }
                strokeWidth="1"
                strokeDasharray="3 4"
              />
              {dot.still && dot.tracking === 'ok' && (
                <circle
                  cx={sx(dot.x)}
                  cy={sy(dot.y)}
                  r="13"
                  fill="none"
                  stroke="var(--nf-color-feedback-live)"
                  strokeWidth="2.5"
                />
              )}
              <circle
                cx={sx(dot.x)}
                cy={sy(dot.y)}
                r="7"
                fill={
                  dot.tracking === 'ok'
                    ? 'var(--nf-color-feedback-info)'
                    : 'var(--nf-color-text-tertiary)'
                }
                stroke="white"
                strokeWidth="2"
              />
            </g>
          )}
        </g>

        <g aria-hidden="true">
          {speakers.map((speaker) => (
            <g key={speaker.label}>
              <circle
                cx={speaker.cx}
                cy={speaker.cy}
                r="11"
                fill="var(--nf-color-surface-raised)"
                stroke="var(--nf-color-border-strong)"
                strokeWidth="1.5"
              />
              <text
                x={speaker.cx}
                y={speaker.cy + 4}
                textAnchor="middle"
                fontSize="12"
                fontWeight="700"
                fill="var(--nf-color-text-primary)"
              >
                {speaker.label}
              </text>
            </g>
          ))}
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

      {legend && (
        <figcaption className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-[var(--nf-color-text-secondary)]">
          {dot && (
            <span className="inline-flex items-center gap-1.5">
              <span
                className="h-2.5 w-2.5 rounded-full border border-white bg-[var(--nf-color-feedback-info)]"
                aria-hidden="true"
              />
              You
            </span>
          )}
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-2.5 w-2.5 rounded-full border-2 border-[var(--accent)]"
              aria-hidden="true"
            />
            Next spot
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2.5 w-2.5 rounded-full bg-[var(--accent)]" aria-hidden="true" />
            Measured
          </span>
          {dot && (
            <span className="inline-flex items-center gap-1.5">
              <span
                className="h-2.5 w-2.5 rounded-full border-2 border-[var(--nf-color-feedback-live)]"
                aria-hidden="true"
              />
              Held still
            </span>
          )}
          {skipped.length > 0 && (
            <span className="inline-flex items-center gap-1.5">
              <span
                className="h-2.5 w-2.5 rounded-full border border-dashed border-[var(--nf-color-text-tertiary)]"
                aria-hidden="true"
              />
              Skipped
            </span>
          )}
        </figcaption>
      )}
    </figure>
  )
}
