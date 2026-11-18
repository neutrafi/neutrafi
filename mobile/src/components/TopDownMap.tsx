import React from 'react';
import { View } from 'react-native';
import Svg, { Circle, G, Line, Polygon, Rect, Text as SvgText } from 'react-native-svg';

import { useTheme } from '../theme/ThemeProvider';
import type { MapPoint, SurveyMap } from '../protocol/types';

const W = 600;
const H = 400;
const PAD = 22;

export function TopDownMap({
  map,
  current,
  uncertaintyRadiusM = 0.12,
  directionDeg,
  height = 270,
}: {
  map: SurveyMap;
  current: MapPoint;
  uncertaintyRadiusM?: number;
  directionDeg?: number;
  height?: number;
}) {
  const { theme } = useTheme();
  const sx = (x: number) => PAD + (x / Math.max(map.widthM, 0.1)) * (W - PAD * 2);
  const sy = (y: number) => PAD + (y / Math.max(map.heightM, 0.1)) * (H - PAD * 2);
  const scale = Math.min((W - PAD * 2) / Math.max(map.widthM, 0.1), (H - PAD * 2) / Math.max(map.heightM, 0.1));
  const currentX = sx(current.xM);
  const currentY = sy(current.yM);
  const radius = Math.max(8, uncertaintyRadiusM * scale);
  const arrowRad = ((directionDeg ?? 270) * Math.PI) / 180;
  const arrowLength = Math.min(70, radius + 46);
  const arrowX = currentX + Math.sin(arrowRad) * arrowLength;
  const arrowY = currentY - Math.cos(arrowRad) * arrowLength;
  const arrowHead = [
    `${arrowX},${arrowY}`,
    `${arrowX - 7 * Math.cos(arrowRad) - 4 * Math.sin(arrowRad)},${arrowY - 7 * Math.sin(arrowRad) + 4 * Math.cos(arrowRad)}`,
    `${arrowX + 7 * Math.cos(arrowRad) - 4 * Math.sin(arrowRad)},${arrowY + 7 * Math.sin(arrowRad) + 4 * Math.cos(arrowRad)}`,
  ].join(' ');

  const gridX = Array.from({ length: Math.floor(map.widthM) + 1 }, (_, index) => index);
  const gridY = Array.from({ length: Math.floor(map.heightM) + 1 }, (_, index) => index);

  return (
    <View style={{ height, borderRadius: theme.radius.panel, overflow: 'hidden', backgroundColor: theme.color.sunken, borderWidth: 1, borderColor: theme.color.border }}>
      <Svg width="100%" height={height} viewBox={`0 0 ${W} ${H}`}>
        <Rect x={sx(0)} y={sy(0)} width={sx(map.widthM) - sx(0)} height={sy(map.heightM) - sy(0)} fill={theme.color.raised} stroke={theme.color.borderStrong} strokeWidth={1.5} rx={10} />
        {gridX.map((value) => (
          <Line key={`gx-${value}`} x1={sx(value)} y1={sy(0)} x2={sx(value)} y2={sy(map.heightM)} stroke={theme.color.chartGrid} strokeWidth={1} />
        ))}
        {gridY.map((value) => (
          <Line key={`gy-${value}`} x1={sx(0)} y1={sy(value)} x2={sx(map.widthM)} y2={sy(value)} stroke={theme.color.chartGrid} strokeWidth={1} />
        ))}

        <Line x1={sx(0)} y1={sy(map.heightM / 2)} x2={sx(map.widthM)} y2={sy(map.heightM / 2)} stroke={theme.color.borderSubtle} strokeWidth={1} strokeDasharray="4 6" />
        <Line x1={sx(map.widthM / 2)} y1={sy(0)} x2={sx(map.widthM / 2)} y2={sy(map.heightM)} stroke={theme.color.borderSubtle} strokeWidth={1} strokeDasharray="4 6" />

        {map.speakers.map((speaker) => (
          <G key={speaker.id}>
            <Circle cx={sx(speaker.xM)} cy={sy(speaker.yM)} r={16} fill={theme.color.sunken} stroke={theme.color.borderStrong} strokeWidth={1.5} />
            <SvgText x={sx(speaker.xM)} y={sy(speaker.yM) + 4} fontSize={12} fontWeight="600" fill={theme.color.ink} textAnchor="middle">
              {speaker.label}
            </SvgText>
          </G>
        ))}

        <G>
          <Circle cx={sx(map.seat.xM)} cy={sy(map.seat.yM)} r={5} fill={theme.color.inkTertiary} />
          <SvgText x={sx(map.seat.xM)} y={sy(map.seat.yM) + 18} fontSize={9} fill={theme.color.inkTertiary} textAnchor="middle">
            seat
          </SvgText>
        </G>

        {map.points.map((point) => {
          const isCurrent = point.id === current.id;
          const captured = point.status === 'captured';
          return (
            <G key={point.id}>
              {isCurrent ? (
                <>
                  <Circle cx={sx(point.xM)} cy={sy(point.yM)} r={radius} fill={theme.color.accentSubtle} stroke={theme.color.accent} strokeWidth={1} strokeDasharray="4 3" opacity={0.95} />
                  <Circle cx={sx(point.xM)} cy={sy(point.yM)} r={radius + 10} fill="none" stroke={theme.color.accent} strokeWidth={0.8} strokeDasharray="2 5" opacity={0.4} />
                </>
              ) : null}
              <Circle
                cx={sx(point.xM)}
                cy={sy(point.yM)}
                r={isCurrent ? 12 : 9}
                fill={isCurrent ? theme.color.accent : captured ? theme.color.ink : theme.color.raised}
                stroke={isCurrent ? theme.color.accent : captured ? theme.color.ink : theme.color.borderStrong}
                strokeWidth={1.5}
              />
              <SvgText
                x={sx(point.xM)}
                y={sy(point.yM) + 3}
                fontSize={isCurrent ? 10 : 8}
                fontWeight="600"
                fill={isCurrent || captured ? theme.color.onAction : theme.color.inkTertiary}
                textAnchor="middle"
              >
                {point.label}
              </SvgText>
            </G>
          );
        })}

        {directionDeg !== undefined ? (
          <G>
            <Line x1={currentX} y1={currentY} x2={arrowX} y2={arrowY} stroke={theme.color.accent} strokeWidth={2.5} strokeLinecap="round" />
            <Polygon points={arrowHead} fill={theme.color.accent} />
          </G>
        ) : null}
      </Svg>
    </View>
  );
}
