import React, { useEffect, useMemo, useRef } from 'react';
import { PanResponder, Pressable, StyleSheet, Text, View } from 'react-native';
import Svg, { Circle, G, Line, Path } from 'react-native-svg';

import { useTheme } from '../theme/ThemeProvider';
import {
  applyKnobDrag,
  clampVolume,
  formatVolume,
  KNOB_END_DEG,
  KNOB_START_DEG,
  stepVolume,
  volumeToAngle,
} from '../protocol/knob';

const SIZE = 248;
const CENTER = SIZE / 2;
const ARC_RADIUS = 104;
const BODY_RADIUS = 72;

function polar(radius: number, degrees: number): { x: number; y: number } {
  const radians = (degrees * Math.PI) / 180;
  return { x: CENTER + radius * Math.cos(radians), y: CENTER + radius * Math.sin(radians) };
}

function arcPath(radius: number, startDeg: number, endDeg: number): string {
  const start = polar(radius, startDeg);
  const end = polar(radius, endDeg);
  const largeArc = endDeg - startDeg > 180 ? 1 : 0;
  return `M ${start.x} ${start.y} A ${radius} ${radius} 0 ${largeArc} 1 ${end.x} ${end.y}`;
}

export function VolumeKnob({
  value,
  onChange,
  disabled = false,
}: {
  value: number;
  onChange: (volume: number) => void;
  disabled?: boolean;
}) {
  const { theme } = useTheme();
  const current = clampVolume(value);
  const valueRef = useRef(current);
  const startRef = useRef(current);
  const onChangeRef = useRef(onChange);

  useEffect(() => {
    valueRef.current = current;
  }, [current]);
  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  const panResponder = useMemo(
    () =>
      PanResponder.create({
        onStartShouldSetPanResponder: () => !disabled,
        onMoveShouldSetPanResponder: () => !disabled,
        onPanResponderGrant: () => {
          startRef.current = valueRef.current;
        },
        onPanResponderMove: (_event, gesture) => {
          const next = applyKnobDrag(startRef.current, gesture.dy);
          valueRef.current = next;
          onChangeRef.current(Math.round(next));
        },
        onPanResponderTerminationRequest: () => false,
      }),
    [disabled],
  );

  const angle = volumeToAngle(current);
  const indicator = polar(BODY_RADIUS - 22, angle);
  const indicatorStart = polar(26, angle);
  const ticks = Array.from({ length: 11 }, (_, index) => {
    const tickAngle = KNOB_START_DEG + (index / 10) * (KNOB_END_DEG - KNOB_START_DEG);
    const outer = polar(ARC_RADIUS - 10, tickAngle);
    const inner = polar(ARC_RADIUS - (index % 5 === 0 ? 18 : 14), tickAngle);
    return { outer, inner, major: index % 5 === 0 };
  });

  return (
    <View style={styles.wrap} {...panResponder.panHandlers}>
      <Svg width={SIZE} height={SIZE} viewBox={`0 0 ${SIZE} ${SIZE}`}>
        <Circle cx={CENTER} cy={CENTER} r={BODY_RADIUS} fill={theme.color.raised} stroke={theme.color.border} strokeWidth={1} />
        <Path d={arcPath(ARC_RADIUS, KNOB_START_DEG, KNOB_END_DEG)} stroke={theme.color.track} strokeWidth={8} fill="none" strokeLinecap="round" />
        {ticks.map((tick, index) => (
          <Line
            key={`tick-${index}`}
            x1={tick.inner.x}
            y1={tick.inner.y}
            x2={tick.outer.x}
            y2={tick.outer.y}
            stroke={tick.major ? theme.color.borderStrong : theme.color.border}
            strokeWidth={tick.major ? 2 : 1}
            strokeLinecap="round"
          />
        ))}
        <Path
          d={arcPath(ARC_RADIUS, KNOB_START_DEG, Math.max(KNOB_START_DEG + 0.1, angle))}
          stroke={theme.color.accent}
          strokeWidth={8}
          fill="none"
          strokeLinecap="round"
        />
        <G>
          <Line
            x1={indicatorStart.x}
            y1={indicatorStart.y}
            x2={indicator.x}
            y2={indicator.y}
            stroke={theme.color.accent}
            strokeWidth={3}
            strokeLinecap="round"
          />
        </G>
        <Circle cx={CENTER} cy={CENTER} r={BODY_RADIUS - 4} fill="none" stroke={theme.color.borderSubtle} strokeWidth={1} />
      </Svg>

      <View pointerEvents="none" style={styles.readout}>
        <Text style={{ color: theme.color.ink, fontFamily: theme.font.mono, fontSize: 43, lineHeight: 48, letterSpacing: -1 }}>
          {formatVolume(current)}
        </Text>
        <Text style={{ color: theme.color.inkTertiary, fontFamily: theme.font.mono, fontSize: 12, marginTop: -2 }}>%</Text>
        <Text style={{ color: theme.color.inkTertiary, fontFamily: theme.font.mono, fontSize: 8, letterSpacing: 1.2, marginTop: 8 }}>
          MASTER VOLUME
        </Text>
      </View>

      <View style={styles.controls} pointerEvents="box-none">
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Volume down"
          disabled={disabled}
          onPress={() => onChange(stepVolume(current, -1))}
          style={({ pressed }) => [styles.stepButton, { borderColor: theme.color.border, backgroundColor: pressed ? theme.color.sunken : theme.color.raised, opacity: disabled ? 0.4 : 1 }]}
        >
          <Text style={{ color: theme.color.ink, fontSize: 22, lineHeight: 24 }}>−</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Volume up"
          disabled={disabled}
          onPress={() => onChange(stepVolume(current, 1))}
          style={({ pressed }) => [styles.stepButton, { borderColor: theme.color.border, backgroundColor: pressed ? theme.color.sunken : theme.color.raised, opacity: disabled ? 0.4 : 1 }]}
        >
          <Text style={{ color: theme.color.ink, fontSize: 22, lineHeight: 24 }}>+</Text>
        </Pressable>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  wrap: {
    width: SIZE,
    height: SIZE + 54,
    alignSelf: 'center',
  },
  readout: {
    position: 'absolute',
    top: 78,
    left: 0,
    right: 0,
    alignItems: 'center',
  },
  controls: {
    position: 'absolute',
    bottom: 0,
    left: 0,
    right: 0,
    flexDirection: 'row',
    justifyContent: 'center',
    gap: 16,
  },
  stepButton: {
    width: 44,
    height: 44,
    borderRadius: 22,
    borderWidth: 1,
    alignItems: 'center',
    justifyContent: 'center',
  },
});
