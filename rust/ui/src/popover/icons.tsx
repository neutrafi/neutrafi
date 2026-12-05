import type { ReactNode } from 'react'

/**
 * A glyph from design/icons/svg. The design renders an icon's drawing across
 * its whole box, so the 24-unit grid is cropped to its 20-unit live area; the
 * stroke stays the design's 1.25 px at 20 px.
 */
function Glyph({
  size,
  className,
  children,
}: {
  size: number
  className?: string
  children: ReactNode
}) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="2 2 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.25}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      {children}
    </svg>
  )
}

type IconProps = { size?: number; className?: string }

export const OutputDeviceIcon = ({ size = 14, className }: IconProps) => (
  <Glyph size={size} className={className}>
    <rect x="3" y="4.5" width="9" height="15" rx="2" />
    <circle cx="7.5" cy="12" r="2.5" />
    <path d="M14 12 H21 M18 8.5 L21.5 12 L18 15.5" />
  </Glyph>
)

export const MeasureIcon = ({ size = 20, className }: IconProps) => (
  <Glyph size={size} className={className}>
    <path d="M3 4 V20.5 M3 4 H6 M3 20.5 H6 M21 4 V20.5 M18 4 H21 M18 20.5 H21" />
    <path d="M6 12 C8 6 10 6 12 12 C14 18 16 18 18 12" />
  </Glyph>
)

export const SettingsIcon = ({ size = 20, className }: IconProps) => (
  <Glyph size={size} className={className}>
    <path d="M18.66 9.84 L21.36 10.35 L21.36 13.65 L18.66 14.16 L18.24 15.18 L19.78 17.45 L17.45 19.78 L15.18 18.24 L14.16 18.66 L13.65 21.36 L10.35 21.36 L9.84 18.66 L8.82 18.24 L6.55 19.78 L4.22 17.45 L5.76 15.18 L5.34 14.16 L2.64 13.65 L2.64 10.35 L5.34 9.84 L5.76 8.82 L4.22 6.55 L6.55 4.22 L8.82 5.76 L9.84 5.34 L10.35 2.64 L13.65 2.64 L14.16 5.34 L15.18 5.76 L17.45 4.22 L19.78 6.55 L18.24 8.82 Z" />
    <circle cx="12" cy="12" r="3.2" />
  </Glyph>
)

export const AppWindowIcon = ({ size = 20, className }: IconProps) => (
  <Glyph size={size} className={className}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="M3 9 H21" />
    <circle cx="6.2" cy="6.5" r="1" />
    <circle cx="9.2" cy="6.5" r="1" />
  </Glyph>
)

export const CloseIcon = ({ size = 14, className }: IconProps) => (
  <Glyph size={size} className={className}>
    <path d="M6 6 L18 18 M18 6 L6 18" />
  </Glyph>
)
