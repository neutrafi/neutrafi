/**
 * The phone side of the v1.3 calibration remote (LOCAL_PROTOCOL §7): a thin
 * renderer of `remote_view` plus the live dot from `position_update`. The
 * desktop writes every user-facing string inside `data`; the phone draws the
 * view's fields and one button per action id in `actions`, and answers with
 * `remote_action` carrying the view's revision.
 */
import React, { useEffect, useRef, useState } from 'react'
import { Pressable, Text, View } from 'react-native'
import Svg, {
  Circle,
  Defs,
  LinearGradient,
  Path,
  Rect,
  Stop,
  Text as SvgText,
} from 'react-native-svg'

import { MapDot, MapRing, TopDownMap } from '../components/TopDownMap'
import {
  Body,
  Button,
  Card,
  Divider,
  Dot,
  Eyebrow,
  Meta,
  Meter,
  Screen,
  StatusBadge,
  Title,
  accentPill,
  glass,
  tinted,
  well,
} from '../components/ui'
import {
  abSelect,
  apply as applyAction,
  blindAnswer,
  chooseArea,
  confirmSetup,
  continueStep,
  fineTune,
  keepPrevious,
  pickTarget,
  removeSpot,
  retry as retryAction,
  setAddon,
  setStrength,
  skip as skipAction,
  startCapture,
  stopHere,
  type RemoteViewRef,
} from '../state/remoteActions'
import { useApp } from '../state/AppState'
import { insideNextRing, shouldTick, tick } from '../state/ringTick'
import { useTheme } from '../theme/ThemeProvider'
import { alpha } from '../theme/tokens'
import type {
  PositionUpdate,
  RemoteAction,
  RemoteActionId,
  RemoteView,
  SurveyMap,
} from '../protocol/types'

// ---------------------------------------------------------------------------
// Defensive readers: `data` shapes are fixed by the protocol table, but a
// reader must never throw on a field the desktop omits.

function asRecord(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {}
}

function asArray(value: unknown): unknown[] {
  return Array.isArray(value) ? value : []
}

function asString(value: unknown, fallback = ''): string {
  return typeof value === 'string' ? value : fallback
}

function asNumber(value: unknown, fallback = 0): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback
}

function asBoolean(value: unknown): boolean {
  return value === true
}

function maybeString(value: unknown): string | undefined {
  return typeof value === 'string' ? value : undefined
}

/** True minus, like the rest of the app. */
const signed = (value: number) => (value < 0 ? `−${-value}` : String(value))

/** Fine-tune readout, e.g. `+1.0`, `0.0`, `−0.5`. */
function fmtBands(value: number): string {
  if (value > 0) return `+${value.toFixed(1)}`
  if (value < 0) return `−${(-value).toFixed(1)}`
  return '0.0'
}

function clampFineTune(value: number): number {
  return Math.min(6, Math.max(-6, Math.round(value * 2) / 2))
}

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

// ---------------------------------------------------------------------------
// Shared pieces

function ViewHead({
  title,
  bodyText,
  center = false,
}: {
  title: string
  bodyText?: string
  center?: boolean
}) {
  const { theme } = useTheme()
  return (
    <>
      <Title>Calibrate</Title>
      <Text
        style={{
          color: theme.color.ink,
          fontSize: 22,
          lineHeight: 28,
          fontWeight: '600',
          textAlign: center ? 'center' : 'left',
        }}
      >
        {title}
      </Text>
      {bodyText ? (
        <Body muted style={center ? { textAlign: 'center' } : undefined}>
          {bodyText}
        </Body>
      ) : null}
    </>
  )
}

function ViewMark({ glyph, color, ink }: { glyph: string; color: string; ink: string }) {
  const { theme } = useTheme()
  return (
    <View
      style={[
        tinted(theme, color, 32),
        {
          width: 64,
          height: 64,
          alignItems: 'center',
          justifyContent: 'center',
          alignSelf: 'center',
        },
      ]}
    >
      <Text style={{ color: ink, fontSize: 30, fontWeight: '600' }}>{glyph}</Text>
    </View>
  )
}

function ChoiceCard({
  title,
  description,
  selected,
  disabled,
  onPress,
}: {
  title: string
  description: string
  selected: boolean
  disabled: boolean
  onPress: () => void
}) {
  const { theme } = useTheme()
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={title}
      accessibilityState={{ selected, disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        selected
          ? [
              tinted(theme, theme.color.accent, theme.radius.card),
              { borderWidth: 1.5, borderColor: theme.color.accent },
            ]
          : glass(theme.glass.control, theme.radius.card),
        { padding: 16, gap: 6, opacity: disabled ? 0.6 : pressed ? 0.85 : 1 },
      ]}
    >
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 8,
        }}
      >
        <Text style={{ color: theme.color.ink, fontSize: 16, fontWeight: '600', flex: 1 }}>
          {title}
        </Text>
        {selected ? (
          <Text style={{ color: theme.color.accentInk, fontSize: 15, fontWeight: '600' }}>✓</Text>
        ) : null}
      </View>
      <Body muted style={{ fontSize: 13, lineHeight: 18 }}>
        {description}
      </Body>
    </Pressable>
  )
}

// ---------------------------------------------------------------------------
// Action buttons (LOCAL_PROTOCOL §7 remote_action; labels are the phone's own)

function ActionButtons({
  view,
  onAction,
}: {
  view: RemoteView
  onAction: (action: RemoteAction) => void
}) {
  const ref: RemoteViewRef = { surveyId: view.surveyId, revision: view.revision }
  const offers = (id: RemoteActionId) => view.actions.includes(id)
  const data = asRecord(view.data)
  const worse = view.view === 'apply' && asString(data.status) === 'worse'
  const buttons: Array<{
    key: string
    label: string
    variant: 'primary' | 'secondary'
    run: () => void
  }> = []
  if (offers('confirm_setup')) {
    buttons.push({
      key: 'confirm_setup',
      label: 'Confirm',
      variant: 'primary',
      run: () => onAction(confirmSetup(ref)),
    })
  }
  if (offers('start_capture')) {
    buttons.push({
      key: 'start_capture',
      label: 'Capture',
      variant: 'primary',
      run: () => onAction(startCapture(ref)),
    })
  }
  if (offers('retry')) {
    buttons.push({
      key: 'retry',
      label: view.view === 'levels' ? 'Test again' : 'Retry',
      variant: 'primary',
      run: () => onAction(retryAction(ref)),
    })
  }
  if (offers('keep_previous')) {
    buttons.push({
      key: 'keep_previous',
      label: 'Keep previous filter',
      variant: 'primary',
      run: () => onAction(keepPrevious(ref)),
    })
  }
  if (offers('apply')) {
    buttons.push({
      key: 'apply',
      label: worse ? 'Use new filter' : 'Apply',
      variant: 'primary',
      run: () => onAction(applyAction(ref)),
    })
  }
  const blind = asRecord(data.blind)
  const labels = asRecord(data.labels)
  if (offers('blind_answer') && maybeString(blind.trialId)) {
    const trialId = asString(blind.trialId)
    buttons.push({
      key: 'blind_answer_x',
      label: `I prefer ${asString(labels.a, 'X')}`,
      variant: 'secondary',
      run: () => onAction(blindAnswer(ref, trialId, 'x')),
    })
    buttons.push({
      key: 'blind_answer_y',
      label: `I prefer ${asString(labels.b, 'Y')}`,
      variant: 'secondary',
      run: () => onAction(blindAnswer(ref, trialId, 'y')),
    })
  }
  if (offers('skip')) {
    buttons.push({
      key: 'skip',
      label: 'Skip spot',
      variant: 'secondary',
      run: () => onAction(skipAction(ref)),
    })
  }
  if (offers('stop_here')) {
    buttons.push({
      key: 'stop_here',
      label: 'Stop here',
      variant: 'secondary',
      run: () => onAction(stopHere(ref)),
    })
  }
  if (offers('continue')) {
    buttons.push({
      key: 'continue',
      label: 'Continue',
      variant: 'primary',
      run: () => onAction(continueStep(ref)),
    })
  }
  return (
    <>
      {buttons.map((button) => (
        <Button
          key={button.key}
          label={button.label}
          variant={button.variant}
          height={48}
          onPress={button.run}
        />
      ))}
    </>
  )
}

// ---------------------------------------------------------------------------
// Per-view renderers

function SetupConfirmView({ data }: { data: Record<string, unknown> }) {
  const { theme } = useTheme()
  const rows = asArray(data.rows).map((row) => {
    const item = asRecord(row)
    return { label: asString(item.label), value: asString(item.value), warn: asBoolean(item.warn) }
  })
  return (
    <Card style={{ gap: 0 }}>
      {rows.map((row, index) => (
        <View key={`row-${row.label}-${index}`}>
          {index > 0 ? <Divider /> : null}
          <View style={{ paddingVertical: 10, gap: 2 }}>
            <Meta>{row.label}</Meta>
            <Text
              style={{
                color: row.warn ? theme.signal.warning : theme.color.ink,
                fontSize: 15,
                fontWeight: '600',
              }}
            >
              {row.value}
            </Text>
          </View>
        </View>
      ))}
    </Card>
  )
}

const SPEAKER_STATE_LABEL: Record<string, string> = {
  waiting: 'Waiting',
  listening: 'Listening…',
  found: 'Found',
  failed: 'Failed',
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
  const cabinetTop = dark ? '#30333B' : '#EEF0F4'
  const cabinetBottom = dark ? '#1B1D23' : '#D3D7DE'
  const cone = dark ? '#0E0F12' : '#9AA0AA'
  const dust = dark ? '#2A2D34' : '#B7BCC4'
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
      <Svg width="100%" height={height} viewBox={`0 0 ${width} ${height}`}>
        <Defs>
          <LinearGradient id="speaker-cabinet" x1="0" y1="0" x2="0" y2="1">
            <Stop offset="0" stopColor={cabinetTop} />
            <Stop offset="1" stopColor={cabinetBottom} />
          </LinearGradient>
          <LinearGradient id="speaker-phone" x1="0" y1="0" x2="0" y2="1">
            <Stop offset="0" stopColor={dark ? '#4A4E58' : '#2B2E35'} />
            <Stop offset="1" stopColor={dark ? '#2C2F36' : '#15171B'} />
          </LinearGradient>
        </Defs>
        <Rect
          x={0}
          y={0}
          width={width}
          height={height}
          fill={alpha('#000000', dark ? 0.26 : 0.05)}
        />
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
                    stroke="#FFFFFF"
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
                    stroke={alpha('#FFFFFF', 0.3)}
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

function SpeakersView({ data }: { data: Record<string, unknown> }) {
  const { theme } = useTheme()
  const speakers = asArray(data.speakers).map((entry) => {
    const item = asRecord(entry)
    return { side: asString(item.side), state: asString(item.state) }
  })
  const spacingM = typeof data.spacingM === 'number' ? data.spacingM : undefined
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

function LevelsView({ data }: { data: Record<string, unknown> }) {
  const { theme } = useTheme()
  const prompt = asString(data.prompt)
  const bodyText = maybeString(data.body)
  const meter = asRecord(data.meter)
  const hasMeter = typeof data.meter === 'object' && data.meter !== null
  const levelDb = asNumber(meter.levelDb)
  const tone = asString(meter.tone, 'good')
  const toneColor =
    tone === 'bad'
      ? theme.signal.danger
      : tone === 'warn'
        ? theme.signal.warning
        : theme.signal.live
  return (
    <View
      style={[tinted(theme, theme.signal.warning, theme.radius.card), { padding: 16, gap: 10 }]}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
        <Dot color={theme.signal.warning} />
        <Text
          style={{
            color: theme.color.ink,
            fontSize: 17,
            lineHeight: 22,
            fontWeight: '600',
            flex: 1,
          }}
        >
          {prompt}
        </Text>
      </View>
      {bodyText ? (
        <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
          {bodyText}
        </Body>
      ) : null}
      {hasMeter ? (
        <View style={{ gap: 6, marginTop: 8 }}>
          <View style={{ flexDirection: 'row', justifyContent: 'space-between' }}>
            <Meta>Mic level</Meta>
            <Text
              style={{ color: toneColor, fontSize: 12, fontWeight: '600' }}
            >{`${signed(Math.round(levelDb))} dBFS`}</Text>
          </View>
          <View style={{ backgroundColor: theme.color.track, borderRadius: 4, height: 8 }}>
            <View
              style={{
                backgroundColor: toneColor,
                borderRadius: 4,
                height: 8,
                width: `${Math.min(100, Math.max(0, ((levelDb + 60) / 60) * 100))}%`,
              }}
            />
          </View>
        </View>
      ) : null}
    </View>
  )
}

function AreaView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: Record<string, unknown>
  onAction: (action: RemoteAction) => void
}) {
  const selected = maybeString(data.selected)
  const choices = asArray(data.choices).map((entry) => {
    const item = asRecord(entry)
    return {
      area: asString(item.area),
      label: asString(item.label),
      description: asString(item.description),
    }
  })
  return (
    <>
      {choices.map((choice) => (
        <ChoiceCard
          key={choice.area}
          title={choice.label}
          description={choice.description}
          selected={selected === choice.area}
          disabled={!view.actions.includes('choose_area')}
          onPress={() =>
            onAction(
              chooseArea(
                { surveyId: view.surveyId, revision: view.revision },
                choice.area === 'sofa' ? 'sofa' : 'seat',
              ),
            )
          }
        />
      ))}
    </>
  )
}

function MeasureView({
  data,
  position,
  recording,
  captureProgress,
  retry,
}: {
  data: Record<string, unknown>
  position: PositionUpdate | null
  recording: boolean
  captureProgress: number
  retry: boolean
}) {
  const { theme } = useTheme()
  const statusColor = retry ? theme.signal.warning : theme.color.accent
  const status = asString(data.status)
  const spots = asRecord(data.spots)
  const captured = asNumber(spots.captured)
  const max = asNumber(spots.max)
  const settled = asBoolean(data.settled)
  const rings: MapRing[] = asArray(data.rings).map((entry) => {
    const item = asRecord(entry)
    const state = asString(item.state, 'todo')
    return {
      xM: asNumber(item.xM),
      yM: asNumber(item.yM),
      radiusM: asNumber(item.radiusM),
      state: state === 'next' || state === 'done' ? state : 'todo',
    }
  })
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

function ResultsView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: Record<string, unknown>
  onAction: (action: RemoteAction) => void
}) {
  const { theme } = useTheme()
  const lines = asArray(data.lines).map((line) => asString(line))
  const spots = asArray(data.spots).map((entry) => {
    const item = asRecord(entry)
    return {
      pointId: asString(item.pointId),
      label: asString(item.label),
      excluded: asBoolean(item.excluded),
    }
  })
  const canRemove = view.actions.includes('remove_spot')
  return (
    <>
      <Card style={{ gap: 8 }}>
        {lines.map((line, index) => (
          <Text key={`line-${index}`} style={{ color: theme.color.ink, fontSize: 14 }}>
            {line}
          </Text>
        ))}
      </Card>
      <Eyebrow>Spots</Eyebrow>
      <Card style={{ gap: 0 }}>
        {spots.map((spot, index) => (
          <View key={spot.pointId || `spot-${index}`}>
            {index > 0 ? <Divider /> : null}
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                minHeight: 40,
              }}
            >
              <Text
                style={{
                  color: spot.excluded ? theme.color.inkTertiary : theme.color.ink,
                  fontSize: 14,
                  flex: 1,
                }}
              >
                {spot.label}
              </Text>
              {spot.excluded ? (
                <Text style={{ color: theme.color.inkTertiary, fontSize: 14, fontWeight: '600' }}>
                  Left out
                </Text>
              ) : canRemove ? (
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={`Remove ${spot.label}`}
                  hitSlop={6}
                  onPress={() =>
                    onAction(
                      removeSpot(
                        { surveyId: view.surveyId, revision: view.revision },
                        spot.pointId,
                      ),
                    )
                  }
                >
                  <Text style={{ color: theme.color.accentInk, fontSize: 14, fontWeight: '600' }}>
                    Remove
                  </Text>
                </Pressable>
              ) : null}
            </View>
          </View>
        ))}
      </Card>
    </>
  )
}

function FineTuneSlider({
  label,
  value,
  disabled,
  onValueChange,
}: {
  label: string
  value: number
  disabled: boolean
  onValueChange: (value: number) => void
}) {
  const { theme } = useTheme()
  const [width, setWidth] = useState(0)
  const widthRef = useRef(0)
  const draggingRef = useRef(false)
  const [dragging, setDragging] = useState(false)
  const [dragValue, setDragValue] = useState(value)
  const dragRef = useRef(value)
  const shown = dragging ? dragValue : value
  const fraction = (clampFineTune(shown) + 6) / 12

  useEffect(() => {
    if (!dragging) {
      dragRef.current = value
      setDragValue(value)
    }
  }, [dragging, value])

  const valueAt = (x: number): number => {
    const trackWidth = widthRef.current
    if (trackWidth <= 0) return value
    const position = Math.min(trackWidth, Math.max(0, x)) / trackWidth
    return clampFineTune(-6 + position * 12)
  }

  const begin = (x: number) => {
    if (disabled) return
    const next = valueAt(x)
    draggingRef.current = true
    dragRef.current = next
    setDragValue(next)
    setDragging(true)
  }

  const move = (x: number) => {
    if (disabled || !draggingRef.current) return
    const next = valueAt(x)
    dragRef.current = next
    setDragValue(next)
  }

  const finish = () => {
    if (!draggingRef.current) return
    draggingRef.current = false
    setDragging(false)
    const next = dragRef.current
    if (next !== value) onValueChange(next)
  }

  const nudge = (delta: number) => {
    if (disabled) return
    const next = clampFineTune(value + delta)
    if (next === value) return
    dragRef.current = next
    setDragValue(next)
    onValueChange(next)
  }

  return (
    <View style={{ gap: 6 }}>
      <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
        <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>{label}</Text>
        <Text
          style={{ color: theme.color.inkTertiary, fontSize: 12, fontWeight: '600' }}
        >{`${fmtBands(shown)} dB`}</Text>
      </View>
      <View
        accessible
        accessibilityRole="adjustable"
        accessibilityLabel={label}
        accessibilityValue={{ min: -6, max: 6, now: shown, text: `${fmtBands(shown)} dB` }}
        accessibilityState={{ disabled }}
        accessibilityActions={[
          { name: 'increment', label: `Increase ${label}` },
          { name: 'decrement', label: `Decrease ${label}` },
        ]}
        onAccessibilityAction={(event) => {
          if (event.nativeEvent.actionName === 'increment') nudge(0.5)
          else if (event.nativeEvent.actionName === 'decrement') nudge(-0.5)
        }}
        onStartShouldSetResponder={() => !disabled}
        onMoveShouldSetResponder={() => !disabled}
        onResponderGrant={(event) => begin(event.nativeEvent.locationX)}
        onResponderMove={(event) => move(event.nativeEvent.locationX)}
        onResponderRelease={finish}
        onResponderTerminate={finish}
        onLayout={(event) => {
          const nextWidth = event.nativeEvent.layout.width
          widthRef.current = nextWidth
          setWidth(nextWidth)
        }}
        style={{ height: 44, justifyContent: 'center', opacity: disabled ? 0.45 : 1 }}
      >
        <View
          pointerEvents="none"
          style={{
            height: 4,
            borderRadius: 2,
            backgroundColor: theme.color.track,
            width: width || undefined,
          }}
        >
          <View
            style={{
              width: `${Math.min(100, Math.max(0, fraction * 100))}%`,
              height: 4,
              borderRadius: 2,
              backgroundImage: `linear-gradient(90deg, ${theme.color.accent2}, ${theme.color.accent})`,
              boxShadow: `0px 0px 6px ${alpha(theme.color.accent, 0.35 * theme.glowK)}`,
            }}
          />
        </View>
        <View
          pointerEvents="none"
          style={{
            position: 'absolute',
            top: 12,
            left: `${Math.min(100, Math.max(0, fraction * 100))}%`,
            marginLeft: -10,
            width: 20,
            height: 20,
            borderRadius: 10,
            backgroundColor: '#FFFFFF',
            borderWidth: 0.5,
            borderColor: 'rgba(0, 0, 0, 0.1)',
            boxShadow: '0px 2px 6px rgba(0, 0, 0, 0.35), 0px 0px 1px rgba(0, 0, 0, 0.15)',
          }}
        />
      </View>
    </View>
  )
}

function TargetView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: Record<string, unknown>
  onAction: (action: RemoteAction) => void
}) {
  const { theme } = useTheme()
  const ref = { surveyId: view.surveyId, revision: view.revision }
  const cards = asArray(data.cards).map((entry) => {
    const item = asRecord(entry)
    return {
      id: asString(item.id),
      name: asString(item.name),
      description: asString(item.description),
      selected: asBoolean(item.selected),
    }
  })
  const saved = asArray(data.saved).map((entry) => {
    const item = asRecord(entry)
    return { id: asString(item.id), name: asString(item.name), selected: asBoolean(item.selected) }
  })
  const fine = asRecord(data.fineTune)
  const bassDb = asNumber(fine.bassDb)
  const trebleDb = asNumber(fine.trebleDb)
  const addons = asRecord(data.addons)
  const addonChip = (addon: 'night' | 'dialogue', label: string) => {
    const on = asBoolean(addons[addon])
    return (
      <Pressable
        key={addon}
        accessibilityRole="button"
        accessibilityLabel={label}
        accessibilityState={{ selected: on }}
        disabled={!view.actions.includes('set_addon')}
        onPress={() => onAction(setAddon(ref, addon, !on))}
        style={({ pressed }) => [
          on ? accentPill(theme, 999) : glass(theme.glass.control, 999),
          {
            flexDirection: 'row',
            alignItems: 'center',
            gap: 6,
            paddingHorizontal: 14,
            paddingVertical: 8,
            opacity: pressed ? 0.85 : 1,
          },
        ]}
      >
        <Text
          style={{
            color: on ? theme.color.onAccent : theme.color.ink,
            fontSize: 14,
            fontWeight: '600',
          }}
        >
          {on ? '✓' : '+'}
        </Text>
        <Text
          style={{
            color: on ? theme.color.onAccent : theme.color.ink,
            fontSize: 14,
            fontWeight: '600',
          }}
        >
          {label}
        </Text>
      </Pressable>
    )
  }
  return (
    <>
      {cards.map((card) => (
        <ChoiceCard
          key={card.id}
          title={card.name}
          description={card.description}
          selected={card.selected}
          disabled={!view.actions.includes('pick_target')}
          onPress={() => onAction(pickTarget(ref, card.id))}
        />
      ))}
      <Card style={{ gap: 14 }}>
        <FineTuneSlider
          label="Bass"
          value={bassDb}
          disabled={!view.actions.includes('fine_tune')}
          onValueChange={(next) => onAction(fineTune(ref, next, trebleDb))}
        />
        <FineTuneSlider
          label="Treble"
          value={trebleDb}
          disabled={!view.actions.includes('fine_tune')}
          onValueChange={(next) => onAction(fineTune(ref, bassDb, next))}
        />
        <View style={{ flexDirection: 'row', gap: 8 }}>
          {addonChip('night', 'Night')}
          {addonChip('dialogue', 'Dialogue')}
        </View>
      </Card>
      {saved.length > 0 ? (
        <View style={{ gap: 8 }}>
          <Eyebrow>Saved targets</Eyebrow>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>
            {saved.map((target) => (
              <Pressable
                key={target.id}
                accessibilityRole="button"
                accessibilityLabel={target.name}
                accessibilityState={{ selected: target.selected }}
                disabled={!view.actions.includes('pick_target')}
                onPress={() => onAction(pickTarget(ref, target.id))}
                style={({ pressed }) => [
                  target.selected ? accentPill(theme, 999) : glass(theme.glass.control, 999),
                  { paddingHorizontal: 14, paddingVertical: 8, opacity: pressed ? 0.85 : 1 },
                ]}
              >
                <Text
                  style={{
                    color: target.selected ? theme.color.onAccent : theme.color.ink,
                    fontSize: 14,
                    fontWeight: '600',
                  }}
                >
                  {target.name}
                </Text>
              </Pressable>
            ))}
          </View>
        </View>
      ) : null}
    </>
  )
}

function StrengthView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: Record<string, unknown>
  onAction: (action: RemoteAction) => void
}) {
  const selected = maybeString(data.selected)
  const rangeNote = maybeString(data.rangeNote)
  const choices = asArray(data.choices).map((entry) => {
    const item = asRecord(entry)
    return {
      strength: asString(item.strength),
      label: asString(item.label),
      description: asString(item.description),
    }
  })
  return (
    <>
      {choices.map((choice) => (
        <ChoiceCard
          key={choice.strength}
          title={choice.label}
          description={choice.description}
          selected={selected === choice.strength}
          disabled={!view.actions.includes('set_strength')}
          onPress={() =>
            onAction(
              setStrength(
                { surveyId: view.surveyId, revision: view.revision },
                choice.strength === 'gentle' || choice.strength === 'strong'
                  ? choice.strength
                  : 'normal',
              ),
            )
          }
        />
      ))}
      {rangeNote ? <Meta>{rangeNote}</Meta> : null}
    </>
  )
}

function ListenView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: Record<string, unknown>
  onAction: (action: RemoteAction) => void
}) {
  const { theme } = useTheme()
  const side = asString(data.side, 'a')
  const labels = asRecord(data.labels)
  const blind = asRecord(data.blind)
  const trialId = maybeString(blind.trialId)
  const trial = asNumber(blind.trial)
  const trials = asNumber(blind.trials)
  const canCompare = view.actions.includes('ab_select')
  const segment = (value: 'a' | 'b', label: string) => {
    const current = side === value
    return (
      <Pressable
        key={value}
        accessibilityRole="button"
        accessibilityLabel={label}
        accessibilityState={{ selected: current, disabled: !canCompare }}
        disabled={!canCompare}
        onPress={() =>
          onAction(abSelect({ surveyId: view.surveyId, revision: view.revision }, value))
        }
        style={({ pressed }) => [
          current ? accentPill(theme, 999) : undefined,
          {
            flex: 1,
            minHeight: 40,
            alignItems: 'center',
            justifyContent: 'center',
            opacity: pressed ? 0.85 : 1,
          },
        ]}
      >
        <Text
          style={{
            color: current ? theme.color.onAccent : theme.color.ink,
            fontSize: 16,
            fontWeight: '600',
          }}
        >
          {label}
        </Text>
      </Pressable>
    )
  }
  return (
    <>
      {trialId ? <Meta>{`Round ${trial} of ${trials}`}</Meta> : null}
      <View
        style={[
          glass(theme.glass.control, 999),
          { flexDirection: 'row', padding: 4, alignSelf: 'center', minWidth: 200 },
        ]}
      >
        {segment('a', asString(labels.a, 'A'))}
        {segment('b', asString(labels.b, 'B'))}
      </View>
    </>
  )
}

const APPLY_STAGES = ['Saving', 'Activating', 'Verifying at the seat'] as const
const APPLY_STAGE_INDEX: Record<string, number> = {
  saving: 0,
  activating: 1,
  verifying: 2,
  verified: 3,
  marginal: 3,
  failed: 3,
  worse: 3,
}

function ApplyView({ data }: { data: Record<string, unknown> }) {
  const { theme } = useTheme()
  const status = asString(data.status, 'saving')
  const stageIndex = APPLY_STAGE_INDEX[status] ?? 0
  const terminal = status === 'marginal' || status === 'failed' || status === 'worse'
  const terminalTone = status === 'marginal' ? theme.signal.warning : theme.signal.danger
  const terminalLabel = status === 'marginal' ? 'Marginal' : 'Fail'
  return (
    <>
      <Card style={{ gap: 0 }}>
        {APPLY_STAGES.map((label, index) => {
          const done = index < stageIndex
          const current = index === stageIndex && !terminal
          return (
            <View key={label}>
              {index > 0 ? <Divider /> : null}
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 46 }}>
                {done ? (
                  <Text
                    style={{ color: theme.signal.live, fontSize: 16, fontWeight: '600', width: 22 }}
                  >
                    ✓
                  </Text>
                ) : (
                  <View style={{ width: 22, alignItems: 'center' }}>
                    <Dot color={current ? theme.color.accent : theme.color.inkTertiary} size={10} />
                  </View>
                )}
                <Text
                  style={{
                    color: done ? theme.color.inkSecondary : theme.color.ink,
                    fontSize: 15,
                    fontWeight: current ? '600' : '500',
                  }}
                >
                  {label}
                </Text>
              </View>
            </View>
          )
        })}
      </Card>
      {terminal ? (
        <View style={[tinted(theme, terminalTone, theme.radius.card), { padding: 16 }]}>
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
            <Dot color={terminalTone} />
            <Text style={{ color: terminalTone, fontSize: 15, fontWeight: '600' }}>
              {terminalLabel}
            </Text>
          </View>
        </View>
      ) : null}
      {status === 'verified' ? <StatusBadge label="Verified" tone="live" /> : null}
    </>
  )
}

function DoneView({ data }: { data: Record<string, unknown> }) {
  const { theme } = useTheme()
  return (
    <>
      <ViewMark glyph="✓" color={theme.signal.live} ink={theme.signal.live} />
      <ViewHead title={asString(data.title)} bodyText={maybeString(data.body)} center />
    </>
  )
}

function ErrorView({ data }: { data: Record<string, unknown> }) {
  const { theme } = useTheme()
  return (
    <>
      <ViewMark glyph="!" color={theme.signal.danger} ink={theme.signal.danger} />
      <ViewHead title={asString(data.title)} bodyText={maybeString(data.body)} center />
    </>
  )
}

// ---------------------------------------------------------------------------
// The view switch

/** Renders one `remote_view`; exported for the render tests. */
export function RemoteSurveyView({
  view,
  position,
  onAction,
  recording = false,
  captureProgress = 0,
}: {
  view: RemoteView
  position: PositionUpdate | null
  onAction: (action: RemoteAction) => void
  /** The phone is recording a sweep; nothing may tick or buzz. */
  recording?: boolean
  /** How far the recording is, 0–100. */
  captureProgress?: number
}) {
  const data = asRecord(view.data)
  const title = asString(data.title)
  const bodyText = maybeString(data.body)
  let body: React.ReactNode = null
  switch (view.view) {
    case 'setup_confirm':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <SetupConfirmView data={data} />
        </>
      )
      break
    case 'speakers':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <SpeakersView data={data} />
        </>
      )
      break
    case 'levels':
      body = (
        <>
          <ViewHead title={title} />
          <LevelsView data={data} />
        </>
      )
      break
    case 'area':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <AreaView view={view} data={data} onAction={onAction} />
        </>
      )
      break
    case 'measure':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <MeasureView
            data={data}
            position={position}
            recording={recording}
            captureProgress={captureProgress}
            retry={view.actions.includes('retry')}
          />
        </>
      )
      break
    case 'results':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <ResultsView view={view} data={data} onAction={onAction} />
        </>
      )
      break
    case 'target':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <TargetView view={view} data={data} onAction={onAction} />
        </>
      )
      break
    case 'strength':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <StrengthView view={view} data={data} onAction={onAction} />
        </>
      )
      break
    case 'listen':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <ListenView view={view} data={data} onAction={onAction} />
        </>
      )
      break
    case 'apply':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <ApplyView data={data} />
        </>
      )
      break
    case 'done':
      body = <DoneView data={data} />
      break
    case 'error':
      body = <ErrorView data={data} />
      break
    default:
      body = <ViewHead title={title} bodyText={bodyText} />
  }
  return (
    <Screen contentStyle={{ gap: 14 }}>
      {body}
      <ActionButtons view={view} onAction={onAction} />
    </Screen>
  )
}

/** The calibration tab while the desktop drives a survey through `remote_view`. */
export function RemoteSurveyScreen() {
  const { remoteView, remotePosition, sendRemoteAction, surveyView, captureProgress } = useApp()
  if (!remoteView) return null
  return (
    <RemoteSurveyView
      view={remoteView}
      position={remotePosition}
      onAction={sendRemoteAction}
      recording={surveyView === 'capturing'}
      captureProgress={captureProgress}
    />
  )
}
