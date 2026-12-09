import { useId } from 'react'

// The two-cycle sine of design/icons/svg/app-mark.svg, scaled to 56 % of the
// tile like design/brand/logo/svg/favicon.svg.
const CURVE =
  'M5.28 12 C5.84 10.16 6.4 8.48 6.96 8.48 C7.52 8.48 8.08 10.16 8.64 12 C9.2 13.84 9.76 15.52 10.32 15.52 C10.88 15.52 11.44 13.84 12 12 C12.56 10.16 13.12 8.48 13.68 8.48 C14.24 8.48 14.8 10.16 15.36 12 C15.92 13.84 16.48 15.52 17.04 15.52 C17.6 15.52 18.16 13.84 18.72 12'

/**
 * The Neutrafi app icon at UI size (design/brand/README.md): the white sine
 * over a cyan fade on the near-black tile. It keeps its own colours in every
 * theme and accent.
 */
export function AppMark({ className, size = 18 }: { className?: string; size?: number }) {
  const id = useId()
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      <defs>
        <linearGradient
          id={`${id}-tile`}
          x1="0"
          y1="0"
          x2="24"
          y2="24"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0" stopColor="#08090B" />
          <stop offset="1" stopColor="#121418" />
        </linearGradient>
        <linearGradient
          id={`${id}-fill`}
          x1="0"
          y1="8.48"
          x2="0"
          y2="15.81"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0" stopColor="#38BDF8" stopOpacity="0.7" />
          <stop offset="0.333" stopColor="#38BDF8" stopOpacity="0.22" />
          <stop offset="0.667" stopColor="#38BDF8" stopOpacity="0.02" />
          <stop offset="1" stopColor="#38BDF8" stopOpacity="0" />
        </linearGradient>
      </defs>
      <rect width="24" height="24" rx="5.37" fill={`url(#${id}-tile)`} />
      <rect
        x="0.25"
        y="0.25"
        width="23.5"
        height="23.5"
        rx="5.12"
        stroke="#FFFFFF"
        strokeOpacity="0.12"
        strokeWidth="0.5"
      />
      <path d={`${CURVE} L18.72 15.81 L5.28 15.81 Z`} fill={`url(#${id}-fill)`} />
      <path
        d={CURVE}
        stroke="#F1F5FB"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
