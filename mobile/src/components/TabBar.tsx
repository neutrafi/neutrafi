import React from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import Svg, { Circle, Line, Path, Rect } from 'react-native-svg';

import { useTheme } from '../theme/ThemeProvider';
import type { Tab } from '../state/AppState';

function TabIcon({ tab, color }: { tab: Tab; color: string }) {
  if (tab === 'home') {
    return (
      <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
        <Path d="M4 10.5 12 4l8 6.5V20h-5v-5.5H9V20H4v-9.5Z" stroke={color} strokeWidth={1.7} strokeLinejoin="round" />
      </Svg>
    );
  }
  if (tab === 'calibrate') {
    return (
      <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
        <Circle cx={12} cy={12} r={8} stroke={color} strokeWidth={1.7} />
        <Circle cx={12} cy={12} r={3.2} stroke={color} strokeWidth={1.7} />
        <Line x1={12} y1={1.5} x2={12} y2={4} stroke={color} strokeWidth={1.7} strokeLinecap="round" />
        <Line x1={12} y1={20} x2={12} y2={22.5} stroke={color} strokeWidth={1.7} strokeLinecap="round" />
        <Line x1={1.5} y1={12} x2={4} y2={12} stroke={color} strokeWidth={1.7} strokeLinecap="round" />
        <Line x1={20} y1={12} x2={22.5} y2={12} stroke={color} strokeWidth={1.7} strokeLinecap="round" />
      </Svg>
    );
  }
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
      <Rect x={4} y={4} width={16} height={16} rx={4} stroke={color} strokeWidth={1.7} />
      <Line x1={8} y1={9} x2={16} y2={9} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
      <Line x1={8} y1={13} x2={16} y2={13} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
      <Line x1={8} y1={17} x2={13} y2={17} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
    </Svg>
  );
}

const LABELS: Record<Tab, string> = { home: 'Home', calibrate: 'Calibrate', settings: 'Settings' };

export function TabBar({ tab, onChange }: { tab: Tab; onChange: (tab: Tab) => void }) {
  const { theme } = useTheme();
  const insets = useSafeAreaInsets();
  return (
    <View style={[styles.bar, { backgroundColor: theme.color.raised, borderTopColor: theme.color.border, paddingBottom: Math.max(insets.bottom, 8) }]}>
      {(['home', 'calibrate', 'settings'] as Tab[]).map((item) => {
        const active = item === tab;
        return (
          <Pressable
            key={item}
            accessibilityRole="tab"
            accessibilityLabel={LABELS[item]}
            accessibilityState={{ selected: active }}
            onPress={() => onChange(item)}
            style={styles.item}
          >
            <View style={[styles.indicator, { backgroundColor: active ? theme.color.accent : 'transparent' }]} />
            <TabIcon tab={item} color={active ? theme.color.accent : theme.color.inkTertiary} />
            <Text style={{ color: active ? theme.color.accent : theme.color.inkTertiary, fontSize: 10, fontWeight: active ? '600' : '500', marginTop: 3 }}>
              {LABELS[item]}
            </Text>
          </Pressable>
        );
      })}
    </View>
  );
}

const styles = StyleSheet.create({
  bar: {
    flexDirection: 'row',
    borderTopWidth: 1,
    paddingTop: 8,
  },
  item: {
    flex: 1,
    minHeight: 52,
    alignItems: 'center',
    justifyContent: 'center',
    gap: 1,
  },
  indicator: {
    position: 'absolute',
    top: -8,
    width: 24,
    height: 2,
    borderRadius: 1,
  },
});
