import { useEffect, useRef } from 'react'
import { Text, View } from 'react-native'
import { MapDot, MapRing, TopDownMap } from '../../components/TopDownMap'
import { Card, Dot, Meta, Meter } from '../../components/ui'
import { insideNextRing, shouldTick, tick } from '../../state/ringTick'
import { useTheme } from '../../theme/ThemeProvider'
import type { MeasureData, PositionUpdate, SurveyMap } from '../../protocol/types'

// ---------------------------------------------------------------------------
// The schematic room map of LOCAL_PROTOCOL §8.1: 6 × 4 m, speakers fixed.
// Positions guide the user only; no capture decision follows from them.

const SCHEMATIC_MAP: SurveyMap = {
  widthM: 6,
  heightM: 4,
  speakers: [
    { id: 'spk_l', label: 'L', xM: 1.1, yM: 0.7 },
    { id: 'spk_r', label: 'R', xM: 4.9, yM: 0.7 },
  ],
  seat: { xM: 3, yM: 2.9 },
  points: [],
}

export function MeasureView({
  data,
  position,
  recording,
  captureProgress,
  retry,
}: {
  data: MeasureData
  position: PositionUpdate | null
  recording: boolean
  captureProgress: number
  retry: boolean
}) {
  const { theme } = useTheme()
  const statusColor = retry ? theme.signal.warning : theme.color.accent
  const status = data.status ?? ''
  const captured = data.spots?.captured ?? 0
  const max = data.spots?.max ?? 0
  const settled = data.settled === true
  const rings: MapRing[] = (data.rings ?? []).map((item) => ({
    xM: item.xM ?? 0,
    yM: item.yM ?? 0,
    radiusM: item.radiusM ?? 0,
    state: item.state ?? 'todo',
  }))
  const dot: MapDot | null = position
    ? {
        xM: position.xM,
        yM: position.yM,
        uncertaintyM: position.uncertaintyM,
        tracking: position.tracking,
        still: position.still,
      }
    : null
  const inside = insideNextRing(dot, rings)
  const wasInside = useRef(false)
  useEffect(() => {
    if (shouldTick(wasInside.current, inside, recording)) tick()
    wasInside.current = inside
  }, [inside, recording])
  return (
    <>
      <TopDownMap map={SCHEMATIC_MAP} rings={rings} dot={dot} height={236} />
      <Card style={{ gap: 10 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
          <Dot testID="measure-status-dot" color={statusColor} />
          <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600', flex: 1 }}>
            {status}
          </Text>
        </View>
        <View
          style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}
        >
          <Meta>{`${captured} of up to ${max} spots`}</Meta>
          {settled ? (
            <Text style={{ color: theme.signal.live, fontSize: 12, fontWeight: '600' }}>
              Settled
            </Text>
          ) : null}
        </View>
        {recording ? (
          <View style={{ gap: 6 }}>
            <Meter value={captureProgress / 100} accent height={8} />
            <Meta>{`Recording · ${Math.round(captureProgress)} %`}</Meta>
          </View>
        ) : null}
      </Card>
    </>
  )
}
