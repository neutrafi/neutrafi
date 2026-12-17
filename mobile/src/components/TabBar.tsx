import React from 'react'
import { Pressable, StyleSheet, Text, View } from 'react-native'
import { useSafeAreaInsets } from 'react-native-safe-area-context'
import Svg, { Circle, Line, Path, Rect } from 'react-native-svg'

import { useTheme } from '../theme/ThemeProvider'
import { accentPill, glass } from './ui'
import type { Tab } from '../state/AppState'

function TabIcon({ tab, color }: { tab: Tab; color: string }) {
  if (tab === 'home') {
    return (
      <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
        <Path
          d="M4 10.5 12 4l8 6.5V20h-5v-5.5H9V20H4v-9.5Z"
          stroke={color}
          strokeWidth={1.7}
          strokeLinejoin="round"
        />
      </Svg>
    )
  }
  if (tab === 'calibrate') {
    return (
      <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
        <Circle cx={12} cy={12} r={8} stroke={color} strokeWidth={1.7} />
        <Circle cx={12} cy={12} r={3.2} stroke={color} strokeWidth={1.7} />
        <Line
          x1={12}
          y1={1.5}
          x2={12}
          y2={4}
          stroke={color}
          strokeWidth={1.7}
          strokeLinecap="round"
        />
        <Line
          x1={12}
          y1={20}
          x2={12}
          y2={22.5}
          stroke={color}
          strokeWidth={1.7}
          strokeLinecap="round"
        />
        <Line
          x1={1.5}
          y1={12}
          x2={4}
          y2={12}
          stroke={color}
          strokeWidth={1.7}
          strokeLinecap="round"
        />
        <Line
          x1={20}
          y1={12}
          x2={22.5}
          y2={12}
          stroke={color}
          strokeWidth={1.7}
          strokeLinecap="round"
        />
      </Svg>
    )
  }
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
      <Rect x={4} y={4} width={16} height={16} rx={4} stroke={color} strokeWidth={1.7} />
      <Line x1={8} y1={9} x2={16} y2={9} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
      <Line x1={8} y1={13} x2={16} y2={13} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
      <Line x1={8} y1={17} x2={13} y2={17} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
    </Svg>
  )
}

const LABELS: Record<Tab, string> = { home: 'Home', calibrate: 'Calibrate', settings: 'Settings' }

/** Floating glass capsule; the selected tab is a lit accent pill (drawTabs in 28-liquid-glass.mjs). */
export function TabBar({ tab, onChange }: { tab: Tab; onChange: (tab: Tab) => void }) {
  const { theme } = useTheme()
  const insets = useSafeAreaInsets()
  return (
    <View
      style={[
        styles.bar,
        glass(theme.glass.bar, theme.radius.full),
        { bottom: Math.max(insets.bottom, 12) },
      ]}
    >
      {(['home', 'calibrate', 'settings'] as Tab[]).map((item) => {
        const active = item === tab
        const color = active ? theme.color.onAccent : theme.color.inkSecondary
        return (
          <Pressable
            key={item}
            accessibilityRole="tab"
            accessibilityLabel={LABELS[item]}
            accessibilityState={{ selected: active }}
            onPress={() => onChange(item)}
            style={[styles.item, active ? accentPill(theme, theme.radius.full) : null]}
          >
            <TabIcon tab={item} color={color} />
            <Text style={{ color, fontSize: 11, fontWeight: active ? '600' : '500', marginTop: 2 }}>
              {LABELS[item]}
            </Text>
          </Pressable>
        )
      })}
    </View>
  )
}

const styles = StyleSheet.create({
  bar: {
    position: 'absolute',
    left: 20,
    right: 20,
    flexDirection: 'row',
    padding: 4,
    gap: 2,
  },
  item: {
    flex: 1,
    minHeight: 52,
    alignItems: 'center',
    justifyContent: 'center',
  },
})
