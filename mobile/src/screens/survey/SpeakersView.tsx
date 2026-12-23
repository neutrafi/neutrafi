import React from 'react'
import { StyleSheet, Text, View } from 'react-native'
import Svg, {
  Circle,
  Defs,
  LinearGradient,
  Path,
  Rect,
  Stop,
  Text as SvgText,
} from 'react-native-svg'
import { Card, Divider, Dot, Meta, well } from '../../components/ui'
import { useTheme } from '../../theme/ThemeProvider'
import { alpha } from '../../theme/tokens'
import type { SpeakersData } from '../../protocol/types'

const SPEAKER_STATE_LABEL: Record<string, string> = {
  waiting: 'Waiting',
  listening: 'Listening…',
  found: 'Found',
  failed: 'Not found',
}

function SpeakerArt({
  speakers,
  activeSide,
}: {
  speakers: Array<{ side: string; state: string }>
  activeSide: string | null
}) {
  const { theme } = useTheme()
  const dark = theme.mode === 'dark'
  const width = 350
  const height = 210
  const cabW = 86
  const cabH = 136
  const top = 29
  const accent = theme.color.accent
  const ink = theme.color.ink
  const live = theme.signal.live
  const { cabinetTop, cabinetBottom, cone, dust, phoneTop, phoneBottom } = theme.illustration
  return (
    <View
      accessible
      accessibilityLabel={
        activeSide
          ? `Speaker illustration, asking about the ${activeSide} speaker`
          : 'Speaker illustration'
      }
      style={[well(theme, 18), { height, overflow: 'hidden' }]}
    >
      <View
        style={[
          StyleSheet.absoluteFill,
          { backgroundColor: alpha(theme.color.shadow, dark ? 0.26 : 0.05) },
        ]}
      />
      <Svg width="100%" height={height} viewBox={`0 0 ${width} ${height}`}>
        <Defs>
          <LinearGradient id="speaker-cabinet" x1="0" y1="0" x2="0" y2="1">
            <Stop offset="0" stopColor={cabinetTop} />
            <Stop offset="1" stopColor={cabinetBottom} />
          </LinearGradient>
          <LinearGradient id="speaker-phone" x1="0" y1="0" x2="0" y2="1">
            <Stop offset="0" stopColor={phoneTop} />
            <Stop offset="1" stopColor={phoneBottom} />
          </LinearGradient>
        </Defs>
        {(['left', 'right'] as const).map((side) => {
          const state = speakers.find((speaker) => speaker.side === side)?.state ?? 'waiting'
          const active = activeSide === side
          const found = state === 'found'
          const cx = side === 'left' ? width * 0.27 : width * 0.73
          const dir = side === 'left' ? 1 : -1
          const wy = top + 80
          return (
            <React.Fragment key={side}>
              {active
                ? [54, 40].map((radius) => (
                    <Circle
                      key={`ring-${radius}`}
                      cx={cx}
                      cy={wy}
                      r={radius}
                      fill="none"
                      stroke={alpha(accent, radius === 54 ? 0.18 : 0.38)}
                      strokeWidth={2}
                    />
                  ))
                : null}
              <Rect
                x={cx - cabW / 2}
                y={top}
                width={cabW}
                height={cabH}
                rx={9}
                fill="url(#speaker-cabinet)"
                stroke={active ? alpha(accent, 0.9) : alpha(ink, 0.2)}
                strokeWidth={active ? 2 : 1}
              />
              <Circle cx={cx} cy={top + 18} r={9} fill={cone} stroke={alpha(ink, 0.2)} />
              <Circle
                cx={cx}
                cy={wy}
                r={28}
                fill={cone}
                stroke={alpha(ink, 0.25)}
                strokeWidth={1.5}
              />
              <Circle cx={cx} cy={wy} r={9} fill={dust} />
              <SvgText
                x={cx}
                y={top + cabH + 18}
                fontSize={12.5}
                fontWeight="600"
                fill={active || found ? ink : theme.color.inkTertiary}
                textAnchor="middle"
              >
                {side === 'left' ? 'Left' : 'Right'}
              </SvgText>
              {found ? (
                <>
                  <Circle
                    cx={cx + cabW / 2 - 9}
                    cy={top - 1}
                    r={9}
                    fill={live}
                    stroke={theme.color.base}
                    strokeWidth={1.5}
                  />
                  <Path
                    d={`M${cx + cabW / 2 - 13} ${top - 1} l3 3 l5 -6`}
                    fill="none"
                    stroke={theme.color.onSignal}
                    strokeWidth={2}
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                </>
              ) : null}
              {active ? (
                <>
                  <Rect
                    x={cx + dir * 6 - 11}
                    y={wy - 4}
                    width={22}
                    height={42}
                    rx={5}
                    fill="url(#speaker-phone)"
                    stroke={alpha(theme.color.highlight, 0.3)}
                    strokeWidth={1}
                  />
                  <Rect
                    x={dir > 0 ? cx + cabW / 2 + 8 : cx - cabW / 2 - 58}
                    y={wy - 42}
                    width={50}
                    height={20}
                    rx={10}
                    fill={alpha(accent, 0.16)}
                    stroke={alpha(accent, 0.55)}
                    strokeWidth={1}
                  />
                  <SvgText
                    x={dir > 0 ? cx + cabW / 2 + 33 : cx - cabW / 2 - 33}
                    y={wy - 28}
                    fontSize={11.5}
                    fontWeight="600"
                    fill={accent}
                    textAnchor="middle"
                  >
                    2–3 cm
                  </SvgText>
                </>
              ) : null}
            </React.Fragment>
          )
        })}
      </Svg>
    </View>
  )
}

export function SpeakersView({ data }: { data: SpeakersData }) {
  const { theme } = useTheme()
  const speakers = (data.speakers ?? []).map((entry) => ({
    side: entry.side ?? '',
    state: entry.state ?? '',
  }))
  const spacingM = data.spacingM
  const activeSide =
    speakers.find((speaker) => speaker.state === 'listening')?.side ??
    speakers.find((speaker) => speaker.state !== 'found' && speaker.state !== 'failed')?.side ??
    null
  return (
    <>
      <SpeakerArt speakers={speakers} activeSide={activeSide} />
      <Card style={{ gap: 0 }}>
        {speakers.map((speaker, index) => {
          const found = speaker.state === 'found'
          const failed = speaker.state === 'failed'
          const color = found
            ? theme.signal.live
            : failed
              ? theme.signal.danger
              : speaker.state === 'waiting'
                ? theme.color.inkSecondary
                : theme.color.accent
          return (
            <View key={speaker.side}>
              {index > 0 ? <Divider /> : null}
              <View
                style={{
                  flexDirection: 'row',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  minHeight: 44,
                }}
              >
                <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                  {speaker.side === 'left'
                    ? 'Left'
                    : speaker.side === 'right'
                      ? 'Right'
                      : speaker.side}
                </Text>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
                  <Dot color={color} size={8} />
                  <Text style={{ color, fontSize: 14, fontWeight: '600' }}>
                    {SPEAKER_STATE_LABEL[speaker.state] ?? speaker.state}
                  </Text>
                </View>
              </View>
            </View>
          )
        })}
        {spacingM !== undefined ? (
          <>
            <Divider />
            <Meta
              style={{ paddingVertical: 10 }}
            >{`Speakers are ${spacingM.toFixed(2)} m apart`}</Meta>
          </>
        ) : null}
      </Card>
    </>
  )
}
