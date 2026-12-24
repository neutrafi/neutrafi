import { useRef, useState } from 'react'
import { Pressable, Text, View } from 'react-native'
import { Card, Eyebrow, accentPill, glass } from '../../components/ui'
import { fineTune, pickTarget, setAddon } from '../../state/remoteActions'
import { useTheme } from '../../theme/ThemeProvider'
import { alpha, TRACK_THUMB } from '../../theme/tokens'
import type { RemoteAction, RemoteView, TargetData } from '../../protocol/types'
import { ChoiceCard } from './ViewParts'
import { fmtBands, clampFineTune } from './format'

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

  /** A scroll took the touch over, so the person did not set a value. */
  const cancel = () => {
    draggingRef.current = false
    setDragging(false)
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
        onResponderTerminate={cancel}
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
            backgroundColor: TRACK_THUMB.fill,
            borderWidth: 0.5,
            borderColor: TRACK_THUMB.border,
            boxShadow: TRACK_THUMB.shadow,
          }}
        />
      </View>
    </View>
  )
}

export function TargetView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: TargetData
  onAction: (action: RemoteAction) => void
}) {
  const { theme } = useTheme()
  const ref = { surveyId: view.surveyId, revision: view.revision }
  const cards = (data.cards ?? []).map((item) => ({
    id: item.id ?? '',
    name: item.name ?? '',
    description: item.description ?? '',
    selected: item.selected === true,
  }))
  const saved = (data.saved ?? []).map((item) => ({
    id: item.id ?? '',
    name: item.name ?? '',
    selected: item.selected === true,
  }))
  const bassDb = data.fineTune?.bassDb ?? 0
  const trebleDb = data.fineTune?.trebleDb ?? 0
  const addons = data.addons ?? {}
  const addonChip = (addon: 'night' | 'dialogue', label: string) => {
    const on = addons[addon] === true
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
