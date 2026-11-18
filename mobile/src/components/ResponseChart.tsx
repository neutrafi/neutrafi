import React from 'react';
import { Text, View } from 'react-native';
import Svg, { Line, Polyline, Text as SvgText } from 'react-native-svg';

import { useTheme } from '../theme/ThemeProvider';
import type { ResponsePoint } from '../protocol/types';

const W = 360;
const H = 150;
const LEFT = 30;
const RIGHT = 10;
const TOP = 12;
const BOTTOM = 22;
const MIN_DB = -6;
const MAX_DB = 6;

export function ResponseChart({ points, height = 150 }: { points?: ResponsePoint[]; height?: number }) {
  const { theme } = useTheme();
  const values = (points ?? []).filter((point) => point.frequencyHz > 0).sort((a, b) => a.frequencyHz - b.frequencyHz);
  if (values.length < 2) {
    return (
      <View style={{ height, borderRadius: theme.radius.panel, borderWidth: 1, borderColor: theme.color.border, backgroundColor: theme.color.raised, alignItems: 'center', justifyContent: 'center' }}>
        <Text style={{ color: theme.color.inkTertiary, fontSize: 11 }}>Response preview unavailable</Text>
      </View>
    );
  }
  const minF = Math.log10(values[0].frequencyHz);
  const maxF = Math.log10(values[values.length - 1].frequencyHz);
  const x = (f: number) =>
    LEFT + ((Math.log10(f) - minF) / Math.max(maxF - minF, 0.001)) * (W - LEFT - RIGHT);
  const y = (db: number) =>
    TOP + ((MAX_DB - Math.min(MAX_DB, Math.max(MIN_DB, db))) / (MAX_DB - MIN_DB)) * (H - TOP - BOTTOM);
  const line = values.map((point) => `${x(point.frequencyHz)},${y(point.splDb)}`).join(' ');

  return (
    <View style={{ height, borderRadius: theme.radius.panel, overflow: 'hidden', borderWidth: 1, borderColor: theme.color.border, backgroundColor: theme.color.raised }}>
      <Svg width="100%" height={height} viewBox={`0 0 ${W} ${H}`}>
        {[100, 1000, 10000].map((frequency) => (
          <React.Fragment key={frequency}>
            <Line x1={x(frequency)} y1={TOP} x2={x(frequency)} y2={H - BOTTOM} stroke={theme.color.chartGrid} strokeWidth={1} />
            <SvgText x={x(frequency)} y={H - 6} fontSize={8} fill={theme.color.inkTertiary} textAnchor="middle">
              {frequency >= 1000 ? `${frequency / 1000}k` : String(frequency)}
            </SvgText>
          </React.Fragment>
        ))}
        {[-4, 0, 4].map((db) => (
          <React.Fragment key={db}>
            <Line x1={LEFT} y1={y(db)} x2={W - RIGHT} y2={y(db)} stroke={db === 0 ? theme.color.chartAxis : theme.color.chartGrid} strokeWidth={1} />
            <SvgText x={LEFT - 5} y={y(db) + 3} fontSize={8} fill={theme.color.inkTertiary} textAnchor="end">
              {db > 0 ? `+${db}` : String(db)}
            </SvgText>
          </React.Fragment>
        ))}
        <Polyline points={line} fill="none" stroke={theme.color.chartCorrected} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
      </Svg>
    </View>
  );
}
