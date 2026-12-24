import { useEffect, useMemo, useRef } from 'react'
import { PanResponder, Pressable, StyleSheet, Text, View } from 'react-native'
import Svg, { Circle, Defs, Ellipse, LinearGradient, Path, Stop } from 'react-native-svg'

import { useTheme } from '../theme/ThemeProvider'
import { alpha } from '../theme/tokens'
import {
  applyKnobDrag,
  clampVolume,
  formatVolume,
  KNOB_END_DEG,
  KNOB_START_DEG,
  MAX_VOLUME,
  MIN_VOLUME,
  pacedDrag,
  stepVolume,
  volumeToAngle,
} from '../protocol/knob'
import { glass } from './ui'

// drawKnob in 28-liquid-glass.mjs: lit arc with round caps, recessed well, raised disc.
const SIZE = 264
const CENTER = SIZE / 2
const RADIUS = 114
const RING = 0.88
const ARC_RADIUS = (RADIUS * (1 + RING)) / 2
const ARC_WIDTH = RADIUS * (1 - RING)
const WELL_RADIUS = RADIUS * 0.8
const DISC_RADIUS = RADIUS * 0.7
const DOT = 10

function polar(radius: number, degrees: number): { x: number; y: number } {
  const radians = (degrees * Math.PI) / 180
  return { x: CENTER + radius * Math.cos(radians), y: CENTER + radius * Math.sin(radians) }
}

function arcPath(radius: number, startDeg: number, endDeg: number): string {
  const start = polar(radius, startDeg)
  const end = polar(radius, endDeg)
  const largeArc = endDeg - startDeg > 180 ? 1 : 0
  return `M ${start.x} ${start.y} A ${radius} ${radius} 0 ${largeArc} 1 ${end.x} ${end.y}`
}

export function VolumeKnob({
  value,
  onChange,
  disabled = false,
}: {
  value: number
  onChange: (volume: number) => void
  disabled?: boolean
}) {
  const { theme } = useTheme()
  const current = clampVolume(value)
  /** The level on screen: a drag that the desktop did not take changes nothing here. */
  const valueRef = useRef(current)
  const startRef = useRef(current)
  const onChangeRef = useRef(onChange)
  const sendRef = useRef(onChange)
  const disabledRef = useRef(disabled)

  useEffect(() => {
    valueRef.current = current
  }, [current])
  useEffect(() => {
    onChangeRef.current = onChange
  }, [onChange])
  useEffect(() => {
    disabledRef.current = disabled
  }, [disabled])

  const panResponder = useMemo(
    () =>
      // eslint-disable-next-line react-hooks/refs -- PanResponder callbacks run on touch events, not during render
      PanResponder.create({
        onStartShouldSetPanResponder: () => !disabledRef.current,
        onMoveShouldSetPanResponder: () => !disabledRef.current,
        onPanResponderGrant: () => {
          startRef.current = valueRef.current
          sendRef.current = pacedDrag((volume) => onChangeRef.current(volume))
        },
        onPanResponderMove: (_event, gesture) => {
          if (disabledRef.current) return
          sendRef.current(Math.round(applyKnobDrag(startRef.current, gesture.dy)))
        },
        onPanResponderTerminationRequest: () => false,
      }),
    [],
  )

  const dark = theme.mode === 'dark'
  const angle = volumeToAngle(current)
  const valueArc = arcPath(ARC_RADIUS, KNOB_START_DEG, Math.max(KNOB_START_DEG + 0.1, angle))
  const indicator = polar(DISC_RADIUS * 0.72, angle)
  const glowK = theme.glowK

  const stepStyle = ({ pressed }: { pressed: boolean }) => [
    glass(theme.glass.control, 22),
    styles.stepButton,
    { opacity: disabled ? 0.4 : pressed ? 0.75 : 1 },
  ]

  return (
    <View style={styles.wrap}>
      {/* The buttons are not inside the dial: iOS hides what an accessible view holds. */}
      <View
        accessible
        style={StyleSheet.absoluteFill}
        accessibilityRole="adjustable"
        accessibilityLabel="Volume"
        accessibilityValue={{
          min: MIN_VOLUME,
          max: MAX_VOLUME,
          now: current,
          text: `${current} percent`,
        }}
        accessibilityState={{ disabled }}
        accessibilityActions={[
          { name: 'increment', label: 'Volume up' },
          { name: 'decrement', label: 'Volume down' },
        ]}
        onAccessibilityAction={(event) => {
          if (disabledRef.current) return
          const step = event.nativeEvent.actionName === 'increment' ? 1 : -1
          onChange(stepVolume(current, step))
        }}
        {...panResponder.panHandlers}
      >
        <Svg width={SIZE} height={SIZE} viewBox={`0 0 ${SIZE} ${SIZE}`}>
          <Defs>
            <LinearGradient
              id="knobArc"
              x1={CENTER - RADIUS}
              y1={CENTER + RADIUS}
              x2={CENTER + RADIUS}
              y2={CENTER - RADIUS}
              gradientUnits="userSpaceOnUse"
            >
              <Stop offset="0" stopColor={theme.color.accent2} />
              <Stop offset="1" stopColor={theme.color.accent} />
            </LinearGradient>
            <LinearGradient id="knobWell" x1="0" y1="0" x2="0" y2="1">
              <Stop offset="0" stopColor={theme.color.shadow} stopOpacity={dark ? 0.38 : 0.07} />
              <Stop offset="1" stopColor={theme.color.highlight} stopOpacity={dark ? 0.05 : 0.7} />
            </LinearGradient>
            <LinearGradient id="knobWellShade" x1="0" y1="0" x2="0" y2="1">
              <Stop offset="0" stopColor={theme.color.shadow} stopOpacity={dark ? 0.55 : 0.14} />
              <Stop offset="0.5" stopColor={theme.color.shadow} stopOpacity={0} />
            </LinearGradient>
          </Defs>
          <Path
            d={arcPath(ARC_RADIUS, KNOB_START_DEG, KNOB_END_DEG)}
            stroke={theme.color.track}
            strokeWidth={ARC_WIDTH}
            fill="none"
          />
          <Path
            d={valueArc}
            stroke={alpha(theme.color.accent, 0.14 * glowK)}
            strokeWidth={ARC_WIDTH + 12}
            fill="none"
            strokeLinecap="round"
          />
          <Path
            d={valueArc}
            stroke={alpha(theme.color.accent, 0.22 * glowK)}
            strokeWidth={ARC_WIDTH + 5}
            fill="none"
            strokeLinecap="round"
          />
          <Path
            d={valueArc}
            stroke="url(#knobArc)"
            strokeWidth={ARC_WIDTH}
            fill="none"
            strokeLinecap="round"
          />
          <Circle cx={CENTER} cy={CENTER} r={WELL_RADIUS} fill="url(#knobWell)" />
          <Circle
            cx={CENTER}
            cy={CENTER}
            r={WELL_RADIUS - 1.5}
            fill="none"
            stroke="url(#knobWellShade)"
            strokeWidth={3}
          />
        </Svg>

        <View
          pointerEvents="none"
          style={[
            styles.disc,
            {
              backgroundImage: `linear-gradient(180deg, ${theme.illustration.knobTop}, ${theme.illustration.knobBottom})`,
              borderTopColor: alpha(theme.color.highlight, dark ? 0.38 : 1),
              borderLeftColor: alpha(theme.color.highlight, dark ? 0.2 : 0.6),
              borderRightColor: alpha(theme.color.highlight, dark ? 0.2 : 0.6),
              borderBottomColor: dark
                ? alpha(theme.color.highlight, 0.04)
                : alpha(theme.color.shadow, 0.08),
              // Raised layer shadow plus a soft inner shade at the bottom.
              boxShadow: `${theme.glass.bar.shadow}, inset 0px -3px 6px ${alpha(theme.color.shadow, dark ? 0.35 : 0.06)}`,
            },
          ]}
        />

        <Svg
          pointerEvents="none"
          style={StyleSheet.absoluteFill}
          width={SIZE}
          height={SIZE}
          viewBox={`0 0 ${SIZE} ${SIZE}`}
        >
          <Defs>
            <LinearGradient id="knobSpecular" x1="0" y1="0" x2="0" y2="1">
              <Stop offset="0" stopColor={theme.color.highlight} stopOpacity={dark ? 0.2 : 0.9} />
              <Stop offset="1" stopColor={theme.color.highlight} stopOpacity={0} />
            </LinearGradient>
          </Defs>
          <Ellipse
            cx={CENTER}
            cy={CENTER - DISC_RADIUS * 0.54}
            rx={DISC_RADIUS * 0.62}
            ry={DISC_RADIUS * 0.36}
            fill="url(#knobSpecular)"
          />
          <Circle
            cx={indicator.x}
            cy={indicator.y}
            r={DOT / 2 + 5}
            fill={alpha(theme.color.accent, 0.18 * glowK)}
          />
          <Circle
            cx={indicator.x}
            cy={indicator.y}
            r={DOT / 2 + 2}
            fill={alpha(theme.color.accent, 0.35 * glowK)}
          />
          <Circle cx={indicator.x} cy={indicator.y} r={DOT / 2} fill={theme.color.accent} />
        </Svg>
      </View>

      <View style={styles.controls} pointerEvents="box-none">
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Volume down"
          disabled={disabled}
          onPress={() => onChange(stepVolume(current, -1))}
          style={stepStyle}
        >
          <Text style={[styles.stepLabel, { color: theme.color.ink }]}>−</Text>
        </Pressable>
        <View pointerEvents="none" style={styles.readout}>
          <Text
            style={{
              color: theme.color.ink,
              fontFamily: theme.font.sans,
              fontSize: 52,
              lineHeight: 58,
              fontWeight: '300',
              letterSpacing: -2,
              fontVariant: ['tabular-nums'],
            }}
            // The readout sits in a fixed 64 pt row, so larger text would overlap the controls.
            maxFontSizeMultiplier={1.2}
          >
            {formatVolume(current)}
          </Text>
          <Text
            style={{
              color: theme.color.inkSecondary,
              fontFamily: theme.font.sans,
              fontSize: 20,
              marginLeft: 3,
            }}
            maxFontSizeMultiplier={1.5}
          >
            %
          </Text>
        </View>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Volume up"
          disabled={disabled}
          onPress={() => onChange(stepVolume(current, 1))}
          style={stepStyle}
        >
          <Text style={[styles.stepLabel, { color: theme.color.ink }]}>+</Text>
        </Pressable>
      </View>
    </View>
  )
}

const styles = StyleSheet.create({
  wrap: {
    width: SIZE,
    height: SIZE + 36,
    alignSelf: 'center',
  },
  disc: {
    position: 'absolute',
    left: CENTER - DISC_RADIUS,
    top: CENTER - DISC_RADIUS,
    width: DISC_RADIUS * 2,
    height: DISC_RADIUS * 2,
    borderRadius: DISC_RADIUS,
    borderWidth: 1,
  },
  controls: {
    position: 'absolute',
    top: SIZE - 34,
    left: 8,
    right: 8,
    height: 64,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
  },
  readout: {
    flexDirection: 'row',
    alignItems: 'baseline',
  },
  stepButton: {
    width: 44,
    height: 44,
    alignItems: 'center',
    justifyContent: 'center',
  },
  stepLabel: {
    fontSize: 22,
    lineHeight: 26,
  },
})
