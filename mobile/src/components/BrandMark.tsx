import Svg, { Defs, LinearGradient, Path, Rect, Stop } from 'react-native-svg'
import { BRAND } from '../theme/tokens'

// The two-cycle sine of the app mark, scaled to 56 % of the tile like the
// favicon.
const CURVE =
  'M5.28 12 C5.84 10.16 6.4 8.48 6.96 8.48 C7.52 8.48 8.08 10.16 8.64 12 C9.2 13.84 9.76 15.52 10.32 15.52 C10.88 15.52 11.44 13.84 12 12 C12.56 10.16 13.12 8.48 13.68 8.48 C14.24 8.48 14.8 10.16 15.36 12 C15.92 13.84 16.48 15.52 17.04 15.52 C17.6 15.52 18.16 13.84 18.72 12'

/**
 * The Neutrafi app icon at UI size: the white sine
 * over a cyan fade on the near-black tile. It keeps its own colours in every
 * theme and accent.
 */
export function BrandMark({ size }: { size: number }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Defs>
        <LinearGradient id="brandTile" x1="0" y1="0" x2="24" y2="24" gradientUnits="userSpaceOnUse">
          <Stop offset="0" stopColor={BRAND.tileTop} />
          <Stop offset="1" stopColor={BRAND.tileBottom} />
        </LinearGradient>
        <LinearGradient
          id="brandFill"
          x1="0"
          y1="8.48"
          x2="0"
          y2="15.81"
          gradientUnits="userSpaceOnUse"
        >
          <Stop offset="0" stopColor={BRAND.glow} stopOpacity={0.7} />
          <Stop offset="0.333" stopColor={BRAND.glow} stopOpacity={0.22} />
          <Stop offset="0.667" stopColor={BRAND.glow} stopOpacity={0.02} />
          <Stop offset="1" stopColor={BRAND.glow} stopOpacity={0} />
        </LinearGradient>
      </Defs>
      <Rect width={24} height={24} rx={5.37} fill="url(#brandTile)" />
      <Rect
        x={0.25}
        y={0.25}
        width={23.5}
        height={23.5}
        rx={5.12}
        stroke={BRAND.tileRim}
        strokeOpacity={0.12}
        strokeWidth={0.5}
      />
      <Path d={`${CURVE} L18.72 15.81 L5.28 15.81 Z`} fill="url(#brandFill)" />
      <Path
        d={CURVE}
        stroke={BRAND.sine}
        strokeWidth={1.5}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </Svg>
  )
}
