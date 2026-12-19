import React from 'react'
import { Text, View } from 'react-native'
import Svg, { Defs, Line, LinearGradient, Path, Stop, Text as SvgText } from 'react-native-svg'

import { useTheme } from '../theme/ThemeProvider'
import { alpha } from '../theme/tokens'
import type { ResponsePoint } from '../protocol/types'
import { well } from './ui'

// drawChart in 27-glass-directions.mjs: 20 Hz to 20 kHz, ±18 dB grid, dashed 0 dB
// reference, accent curve 2.5 px with a glow and an area fill.
// View box in points: the chart sits in a card 318 pt wide at the 390 pt reference width.
const W = 318
const H = 170
const LEFT = 32
const RIGHT = 10
const TOP = 12
const BOTTOM = 22
const MIN_HZ = 20
const MAX_HZ = 20000
const RANGE_DB = 18

const label = (db: number) => (db > 0 ? `+${db}` : db < 0 ? `−${-db}` : '0')

export function ResponseChart({
  points,
  height = 170,
}: {
  points?: ResponsePoint[]
  height?: number
}) {
  const { theme } = useTheme()
  const values = (points ?? [])
    .filter((point) => point.frequencyHz > 0)
    .sort((a, b) => a.frequencyHz - b.frequencyHz)
  if (values.length < 2) {
    return (
      <View
        accessibilityRole="image"
        accessibilityLabel="Response preview unavailable"
        style={[
          well(theme, theme.radius.tile),
          { height, alignItems: 'center', justifyContent: 'center' },
        ]}
      >
        <Text style={{ color: theme.color.inkTertiary, fontSize: 12 }}>
          Response preview unavailable
        </Text>
      </View>
    )
  }
  const x = (f: number) =>
    LEFT +
    ((Math.log10(Math.min(MAX_HZ, Math.max(MIN_HZ, f))) - Math.log10(MIN_HZ)) / 3) *
      (W - LEFT - RIGHT)
  const y = (db: number) =>
    TOP +
    ((RANGE_DB - Math.min(RANGE_DB, Math.max(-RANGE_DB, db))) / (2 * RANGE_DB)) * (H - TOP - BOTTOM)
  const curve = values
    .map(
      (point, index) =>
        `${index ? 'L' : 'M'}${x(point.frequencyHz).toFixed(1)} ${y(point.splDb).toFixed(1)}`,
    )
    .join(' ')
  const first = x(values[0].frequencyHz).toFixed(1)
  const last = x(values[values.length - 1].frequencyHz).toFixed(1)
  const area = `${curve} L${last} ${H - BOTTOM} L${first} ${H - BOTTOM} Z`
  const accent = theme.color.accent

  return (
    <View
      accessibilityRole="image"
      accessibilityLabel={`Response preview from ${Math.round(values[0].frequencyHz)} Hz to ${Math.round(values[values.length - 1].frequencyHz)} Hz, between ${Math.round(Math.min(...values.map((p) => p.splDb)))} and ${Math.round(Math.max(...values.map((p) => p.splDb)))} dB.`}
      style={[well(theme, theme.radius.tile), { height, overflow: 'hidden' }]}
    >
      <Svg width="100%" height={height} viewBox={`0 0 ${W} ${H}`}>
        <Defs>
          <LinearGradient id="responseArea" x1="0" y1="0" x2="0" y2="1">
            <Stop offset="0" stopColor={accent} stopOpacity={0.28} />
            <Stop offset="1" stopColor={accent} stopOpacity={0} />
          </LinearGradient>
        </Defs>
        {[-18, -9, 0, 9, 18].map((db) => (
          <React.Fragment key={db}>
            <Line
              x1={LEFT}
              y1={y(db)}
              x2={W - RIGHT}
              y2={y(db)}
              stroke={db === 0 ? theme.color.axis : theme.color.grid}
              strokeWidth={1}
            />
            <SvgText
              x={LEFT - 5}
              y={y(db) + 3.5}
              fontSize={11}
              fill={theme.color.inkTertiary}
              textAnchor="end"
            >
              {label(db)}
            </SvgText>
          </React.Fragment>
        ))}
        {[100, 1000, 10000].map((frequency) => (
          <React.Fragment key={frequency}>
            <Line
              x1={x(frequency)}
              y1={TOP}
              x2={x(frequency)}
              y2={H - BOTTOM}
              stroke={theme.color.grid}
              strokeWidth={1}
            />
            <SvgText
              x={x(frequency)}
              y={H - 6}
              fontSize={11}
              fill={theme.color.inkTertiary}
              textAnchor="middle"
            >
              {frequency >= 1000 ? `${frequency / 1000}k` : String(frequency)}
            </SvgText>
          </React.Fragment>
        ))}
        <Line
          x1={LEFT}
          y1={y(0)}
          x2={W - RIGHT}
          y2={y(0)}
          stroke={alpha(theme.color.ink, 0.7)}
          strokeWidth={1.5}
          strokeDasharray="6 5"
        />
        <Path d={area} fill="url(#responseArea)" />
        <Path
          d={curve}
          fill="none"
          stroke={alpha(accent, 0.16 * theme.glowK)}
          strokeWidth={10}
          strokeLinejoin="round"
          strokeLinecap="round"
        />
        <Path
          d={curve}
          fill="none"
          stroke={alpha(accent, 0.3 * theme.glowK)}
          strokeWidth={5}
          strokeLinejoin="round"
          strokeLinecap="round"
        />
        <Path
          d={curve}
          fill="none"
          stroke={accent}
          strokeWidth={2.5}
          strokeLinejoin="round"
          strokeLinecap="round"
        />
      </Svg>
    </View>
  )
}
