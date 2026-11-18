import React, { useState } from 'react';
import { Pressable, Text, View } from 'react-native';
import Svg, { Circle, Line, Path } from 'react-native-svg';

import { ProfilePicker } from '../components/ProfilePicker';
import { VolumeKnob } from '../components/VolumeKnob';
import { Button, Card, Meta, MetricCard, Screen, StatusBadge, Title, Toggle } from '../components/ui';
import { useApp } from '../state/AppState';
import { useTheme } from '../theme/ThemeProvider';

function GearIcon({ color }: { color: string }) {
  return (
    <Svg width={20} height={20} viewBox="0 0 24 24" fill="none">
      <Circle cx={12} cy={12} r={3.2} stroke={color} strokeWidth={1.7} />
      <Path d="M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06-2.83 2.83-.06-.06A1.7 1.7 0 0 0 15 19.4a1.7 1.7 0 0 0-1 .6 1.7 1.7 0 0 0-.4 1.1V21h-4v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.87.34l-.06.06-2.83-2.83.06-.06A1.7 1.7 0 0 0 4.6 15a1.7 1.7 0 0 0-.6-1 1.7 1.7 0 0 0-1.1-.4H3v-4h.1A1.7 1.7 0 0 0 4.6 8.5a1.7 1.7 0 0 0-.34-1.87l-.06-.06 2.83-2.83.06.06A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-.6 1.7 1.7 0 0 0 .4-1.1V3h4v.1A1.7 1.7 0 0 0 15.5 4.6a1.7 1.7 0 0 0 1.87-.34l.06-.06 2.83 2.83-.06.06A1.7 1.7 0 0 0 19.4 9c.14.38.38.72.7 1 .3.25.68.4 1.1.4h.1v4h-.1a1.7 1.7 0 0 0-1.1.4 1.7 1.7 0 0 0-.7 1.1Z" stroke={color} strokeWidth={1.5} strokeLinejoin="round" />
    </Svg>
  );
}

function SpeakerIcon({ color, muted }: { color: string; muted: boolean }) {
  return (
    <Svg width={20} height={20} viewBox="0 0 24 24" fill="none">
      <Path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4v-5Z" fill={color} />
      {muted ? (
        <>
          <Line x1={16} y1={9} x2={21} y2={15} stroke={color} strokeWidth={1.8} strokeLinecap="round" />
          <Line x1={21} y1={9} x2={16} y2={15} stroke={color} strokeWidth={1.8} strokeLinecap="round" />
        </>
      ) : (
        <>
          <Path d="M15.5 9a4.5 4.5 0 0 1 0 6" stroke={color} strokeWidth={1.7} strokeLinecap="round" />
          <Path d="M18 6.5a8 8 0 0 1 0 11" stroke={color} strokeWidth={1.7} strokeLinecap="round" />
        </>
      )}
    </Svg>
  );
}

export function HomeScreen() {
  const { theme } = useTheme();
  const {
    snapshot,
    connection,
    desktopName,
    activeProfile,
    profiles,
    notice,
    clearNotice,
    setVolume,
    setMute,
    setCorrection,
    bypassHold,
    bypassRelease,
    switchProfile,
    openPair,
    setTab,
  } = useApp();
  const [pickerOpen, setPickerOpen] = useState(false);

  if (!snapshot) {
    return (
      <Screen>
        <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'flex-start' }}>
          <Title>Home</Title>
          <StatusBadge label={connection === 'connecting' ? 'Connecting' : 'Offline'} tone="neutral" />
        </View>
        <Card style={{ gap: 8 }}>
          <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>
            {connection === 'connecting' ? 'Connecting to your Mac…' : 'No desktop connected'}
          </Text>
          <Text style={{ color: theme.color.inkSecondary, fontSize: 12, lineHeight: 18 }}>
            Open Neutrafi on the same Wi-Fi network, then pair this phone.
          </Text>
          <Button label="Pair a desktop" height={44} onPress={openPair} />
        </Card>
      </Screen>
    );
  }

  const volume = snapshot.volume;
  const correctionOn = snapshot.correctionEnabled;
  const bypassed = snapshot.bypassed;
  const profileName = activeProfile?.name ?? 'No profile';

  return (
    <Screen>
      <View style={{ flexDirection: 'row', alignItems: 'flex-start', justifyContent: 'space-between' }}>
        <View style={{ gap: 4 }}>
          <Title>Home</Title>
          <Meta>{desktopName || 'Studio Mac'} · {snapshot.output?.name ?? 'No output'} · {snapshot.output ? `${Math.round(snapshot.output.sampleRateHz / 1000)} kHz` : '—'}</Meta>
        </View>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <StatusBadge label={connection === 'connected' ? 'Connected' : 'Offline'} tone={connection === 'connected' ? 'live' : 'neutral'} />
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Paired desktop settings"
            onPress={openPair}
            style={{ width: 44, height: 44, borderRadius: 12, borderWidth: 1, borderColor: theme.color.border, backgroundColor: theme.color.raised, alignItems: 'center', justifyContent: 'center' }}
          >
            <GearIcon color={theme.color.inkSecondary} />
          </Pressable>
        </View>
      </View>

      {notice ? (
        <Pressable onPress={clearNotice} style={{ backgroundColor: theme.color.warningSurface, borderWidth: 1, borderColor: theme.color.border, borderRadius: theme.radius.control, padding: 10 }}>
          <Text style={{ color: theme.color.ink, fontSize: 11 }}>{notice}</Text>
        </Pressable>
      ) : null}

      <View style={{ flexDirection: 'row', gap: 8, alignItems: 'center' }}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Active profile ${profileName}. Change profile.`}
          onPress={() => setPickerOpen(true)}
          style={{
            flex: 1,
            minHeight: 44,
            borderRadius: theme.radius.control,
            borderWidth: 1,
            borderColor: theme.color.border,
            backgroundColor: theme.color.raised,
            paddingHorizontal: 12,
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
          }}
        >
          <View style={{ flex: 1, gap: 1 }}>
            <Text numberOfLines={1} style={{ color: theme.color.ink, fontSize: 13, fontWeight: '600' }}>{profileName}</Text>
            <Meta>{activeProfile?.kind === 'headphone' ? 'Headphone correction' : activeProfile?.kind === 'speaker' ? 'Speaker & room' : 'No correction'}</Meta>
          </View>
          <Text style={{ color: theme.color.inkTertiary, fontSize: 16, marginLeft: 8 }}>⌄</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={snapshot.mute ? 'Unmute' : 'Mute'}
          accessibilityState={{ selected: snapshot.mute }}
          onPress={() => setMute(!snapshot.mute)}
          style={{
            width: 56,
            height: 56,
            borderRadius: 12,
            borderWidth: 1,
            borderColor: snapshot.mute ? theme.color.accent : theme.color.border,
            backgroundColor: snapshot.mute ? theme.color.accentSubtle : theme.color.raised,
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          <SpeakerIcon color={snapshot.mute ? theme.color.accent : theme.color.ink} muted={snapshot.mute} />
          <Text style={{ color: snapshot.mute ? theme.color.accent : theme.color.inkTertiary, fontSize: 8, marginTop: 2, fontWeight: '600' }}>{snapshot.mute ? 'MUTED' : 'MUTE'}</Text>
        </Pressable>
      </View>

      <VolumeKnob value={volume} onChange={setVolume} />

      <Card style={{ gap: 12 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
          <View style={{ flex: 1 }}>
            <Text style={{ color: theme.color.ink, fontSize: 13, fontWeight: '600' }}>Correction</Text>
            <Text style={{ color: theme.color.inkTertiary, fontSize: 11, marginTop: 2 }}>
              {correctionOn ? `On · ${activeProfile?.kind === 'headphone' ? 'headphone' : 'speaker & room'}` : 'Off · normal playback'}
            </Text>
          </View>
          <Toggle label="Correction" value={correctionOn} onChange={setCorrection} />
        </View>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Hold to bypass correction"
          accessibilityState={{ disabled: !correctionOn, selected: bypassed }}
          disabled={!correctionOn}
          onPressIn={bypassHold}
          onPressOut={bypassRelease}
          style={({ pressed }) => ({
            minHeight: 48,
            borderRadius: theme.radius.control,
            borderWidth: 1,
            borderColor: bypassed || pressed ? theme.color.accent : theme.color.border,
            backgroundColor: bypassed || pressed ? theme.color.accentSubtle : theme.color.sunken,
            alignItems: 'center',
            justifyContent: 'center',
            opacity: correctionOn ? 1 : 0.5,
          })}
        >
          <Text style={{ color: bypassed ? theme.color.accent : theme.color.ink, fontSize: 13, fontWeight: '600' }}>
            {bypassed ? 'Bypassing · release to restore' : 'Hold to bypass'}
          </Text>
        </Pressable>
        <Meta>{correctionOn ? 'Momentary A/B. Correction stays on; release restores it.' : 'Turn Correction on to A/B.'}</Meta>
      </Card>

      <View style={{ flexDirection: 'row', gap: 12 }}>
        <MetricCard label="Safety" value={`${snapshot.headroomDb >= 0 ? '' : '−'}${Math.abs(snapshot.headroomDb).toFixed(1)} dB`} note="headroom" />
        <MetricCard label="Latency" value="2.1 ms" note="local" />
      </View>

      <Card style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
        <View style={{ flex: 1, gap: 3 }}>
          <Text style={{ color: theme.color.ink, fontSize: 13, fontWeight: '600' }}>Re-verify this room</Text>
          <Text style={{ color: theme.color.inkTertiary, fontSize: 11 }}>41 days since the last sweep.</Text>
        </View>
        <Button label="Verify" height={40} onPress={() => setTab('calibrate')} style={{ paddingHorizontal: 18 }} />
      </Card>

      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: theme.color.live }} />
        <Text style={{ color: theme.color.inkTertiary, fontSize: 10 }}>Local network only · no cloud · no account</Text>
      </View>

      <ProfilePicker
        visible={pickerOpen}
        profiles={profiles}
        activeProfileId={snapshot.activeProfileId}
        onSelect={switchProfile}
        onClose={() => setPickerOpen(false)}
      />
    </Screen>
  );
}
