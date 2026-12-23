import { useEffect, useState } from 'react'
import { Pressable, Text, View } from 'react-native'

import { Notice, openAppSettings, useAnnouncement } from '../components/Notice'
import { ResponseChart } from '../components/ResponseChart'
import { TopDownMap } from '../components/TopDownMap'
import {
  accentPill,
  Body,
  Button,
  Card,
  Divider,
  Dot,
  Eyebrow,
  glass,
  Meta,
  Meter,
  MetricCard,
  Screen,
  SectionTitle,
  StatusBadge,
  tinted,
  Title,
  WarningCard,
} from '../components/ui'
import { onAppForeground } from '../state/foreground'
import { retryText } from '../state/reconnectText'
import { useApp } from '../state/AppState'
import { rateText } from '../state/soundText'
import { useTheme } from '../theme/ThemeProvider'
import { micPermissionLabel, readMicPermission, type MicReading } from './micPermission'
import { RemoteSurveyScreen } from './RemoteSurveyScreen'

/** True minus for negative numbers. */
const signed = (value: number) => (value < 0 ? `−${-value}` : String(value))

function ProgressSegments({ index, count }: { index: number; count: number }) {
  const { theme } = useTheme()
  return (
    <View style={{ flexDirection: 'row', gap: 4 }}>
      {Array.from({ length: count }, (_, item) => {
        const done = item + 1 < index
        const current = item + 1 === index
        return (
          <View
            key={`segment-${item}`}
            style={[
              { flex: 1, height: 6, borderRadius: 3 },
              current
                ? accentPill(theme, 3)
                : { backgroundColor: done ? theme.color.accent : theme.color.track },
            ]}
          />
        )
      })}
    </View>
  )
}

function PermissionRow({ label, value, tone }: { label: string; value: string; tone?: string }) {
  const { theme } = useTheme()
  return (
    <View
      style={{
        flexDirection: 'row',
        justifyContent: 'space-between',
        minHeight: 32,
        alignItems: 'center',
      }}
    >
      <Text style={{ color: theme.color.ink, fontSize: 14 }}>{label}</Text>
      <Text style={{ color: tone ?? theme.color.inkTertiary, fontSize: 13, fontWeight: '500' }}>
        {value}
      </Text>
    </View>
  )
}

/** Round status mark: tinted disc with a glyph. */
function StatusMark({ glyph, color, ink }: { glyph: string; color: string; ink: string }) {
  const { theme } = useTheme()
  return (
    <View
      style={[
        tinted(theme, color, 28),
        { width: 56, height: 56, alignItems: 'center', justifyContent: 'center' },
      ]}
    >
      <Text style={{ color: ink, fontSize: 26, fontWeight: '600' }}>{glyph}</Text>
    </View>
  )
}

function Footnote({ children }: { children: string }) {
  const { theme } = useTheme()
  return (
    <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8 }}>
      <Dot color={theme.signal.live} size={6} />
      <Meta>{children}</Meta>
    </View>
  )
}

export function CalibrateScreen() {
  const { theme } = useTheme()
  const {
    phase,
    mode,
    connection,
    desktopName,
    snapshot,
    resume,
    surveyView,
    guidance,
    remoteView,
    captureRequest,
    captureResult,
    captureProgress,
    resumeText,
    joinSurvey,
    beginCapture,
    cancelCapture,
    nextPoint,
    redoPoint,
    leaveSurvey,
    dismissSurvey,
    openPair,
    reconnect,
    notice,
    clearNotice,
    micBlocked,
    retryAt,
  } = useApp()
  const retryLine = connection === 'offline' ? retryText(retryAt) : null
  const [micReading, setMicReading] = useState<MicReading | null>(null)
  // The status line is announced to screen readers as the survey moves on.
  const statusLine =
    surveyView === 'capturing' ? 'Hold the phone still' : (guidance?.guidance.text ?? null)
  useAnnouncement(statusLine)

  // Re-read the microphone status when a join is refused and when the app returns.
  useEffect(() => {
    let live = true
    const refresh = () => {
      void readMicPermission().then((reading) => {
        if (live) setMicReading(reading)
      })
    }
    refresh()
    const unsubscribe = onAppForeground(refresh)
    return () => {
      live = false
      unsubscribe()
    }
  }, [micBlocked, surveyView])

  // While the desktop drives the survey through `remote_view`, the phone is a
  // thin renderer of that view (LOCAL_PROTOCOL §7).
  if (remoteView) {
    return <RemoteSurveyScreen />
  }

  if (phase === 'pair') {
    return (
      <Screen>
        <Title>Calibrate</Title>
        <Card style={{ gap: 10 }}>
          <SectionTitle>Pair a desktop first</SectionTitle>
          <Body muted>
            A room survey runs on your desktop. Pair this phone to join it as a microphone.
          </Body>
          <Button label="Pair a desktop" height={48} onPress={openPair} />
        </Card>
      </Screen>
    )
  }

  if (!snapshot) {
    // Paired, but the desktop has not sent its state yet, or cannot be reached.
    const offline = phase === 'ready' && connection === 'offline'
    return (
      <Screen>
        <Title>Calibrate</Title>
        <Card style={{ gap: 10 }}>
          <SectionTitle>{offline ? 'Desktop offline' : 'Connecting to your desktop…'}</SectionTitle>
          <Body muted>
            {offline
              ? 'This phone is paired, but it cannot reach your desktop right now.'
              : 'A room survey runs on your desktop. It is available once this phone is connected.'}
          </Body>
          {retryLine ? <Meta>{retryLine}</Meta> : null}
          {offline ? (
            <Button label="Reconnect" height={48} onPress={() => void reconnect()} />
          ) : null}
        </Card>
      </Screen>
    )
  }

  if (surveyView === 'ended') {
    return (
      <Screen>
        <View
          style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}
        >
          <Title>Calibrate</Title>
          <StatusBadge label="Survey ended" tone="neutral" />
        </View>
        <Card style={{ alignItems: 'center', gap: 10, paddingVertical: 28 }}>
          <StatusMark glyph="✓" color={theme.signal.live} ink={theme.color.live} />
          <SectionTitle>The measurement ended on the desktop.</SectionTitle>
          <Body muted style={{ textAlign: 'center' }}>
            Continue on the desktop. Done returns to Home.
          </Body>
          <Button
            label="Done"
            height={48}
            onPress={dismissSurvey}
            style={{ alignSelf: 'stretch', marginTop: 6 }}
          />
        </Card>
      </Screen>
    )
  }

  if (surveyView === 'result' && captureResult) {
    const result = captureResult
    const accepted = result.accepted
    return (
      <Screen>
        <View
          style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}
        >
          <Title>Calibrate</Title>
          <Meta>{guidance ? `Spot ${guidance.pointIndex} of ${guidance.pointCount}` : ''}</Meta>
        </View>
        {guidance ? (
          <ProgressSegments index={guidance.pointIndex} count={guidance.pointCount} />
        ) : null}

        <View style={{ alignItems: 'center', gap: 6, marginTop: 4 }}>
          <StatusMark
            glyph={accepted ? '✓' : '!'}
            color={accepted ? theme.signal.live : theme.signal.warning}
            ink={accepted ? theme.color.live : theme.color.warning}
          />
          <Title style={{ fontSize: 24, lineHeight: 30, marginTop: 4 }}>
            {accepted
              ? guidance
                ? `Spot ${guidance.pointIndex} measured`
                : 'Spot measured'
              : 'Spot not usable'}
          </Title>
          <Meta>
            {accepted
              ? `SNR ${result.metrics.snrDb.toFixed(0)} dB · drift ${result.metrics.driftMs.toFixed(1)} ms`
              : (result.reason ?? 'The capture was not usable.')}
          </Meta>
          {accepted ? (
            <StatusBadge
              label={`Uncertainty improved ${Math.round(result.uncertainty.improvedPct)} %`}
              tone="live"
            />
          ) : null}
        </View>

        {accepted && result.warning ? (
          <WarningCard title="Capture warning">{result.warning}</WarningCard>
        ) : null}

        <Card style={{ gap: 10 }}>
          <Eyebrow>Captured response</Eyebrow>
          <ResponseChart points={result.responsePreview} height={170} />
        </Card>

        <View style={{ flexDirection: 'row', gap: 8 }}>
          <MetricCard label="SNR" value={`${result.metrics.snrDb.toFixed(0)} dB`} />
          <MetricCard label="Drift" value={`${result.metrics.driftMs.toFixed(1)} ms`} />
          <MetricCard
            label="Position"
            value={`± ${Math.round(result.metrics.positionUncertaintyM * 100)} cm`}
          />
        </View>

        {mode === 'mock' ? (
          <>
            <Button
              label={
                guidance && guidance.pointIndex >= guidance.pointCount
                  ? 'Finish survey'
                  : 'Next spot'
              }
              height={52}
              onPress={nextPoint}
            />
            <Button
              label={accepted ? 'Measure this spot again' : 'Measure again'}
              variant="secondary"
              height={48}
              onPress={redoPoint}
            />
          </>
        ) : (
          <Meta style={{ textAlign: 'center' }}>The next spot is started on the desktop.</Meta>
        )}
        <Pressable
          onPress={leaveSurvey}
          style={{ minHeight: 44, alignItems: 'center', justifyContent: 'center' }}
        >
          <Text style={{ color: theme.color.inkSecondary, fontSize: 14, fontWeight: '500' }}>
            Disconnect
          </Text>
        </Pressable>
        <Footnote>Captures stay on this phone and your desktop.</Footnote>
      </Screen>
    )
  }

  if (surveyView === 'position' || surveyView === 'capturing') {
    const current = guidance?.nextPoint ?? null
    const index = guidance?.pointIndex
    const capturing = surveyView === 'capturing'
    const waiting = !captureRequest && !capturing
    const secondsLeft = captureRequest
      ? Math.max(0, Math.ceil((captureRequest.durationMs * (100 - captureProgress)) / 100000))
      : null
    const level = guidance?.level
    return (
      <Screen contentStyle={{ gap: 14 }}>
        <View
          style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}
        >
          <Title>Calibrate</Title>
          {guidance ? <Meta>{`Spot ${guidance.pointIndex} of ${guidance.pointCount}`}</Meta> : null}
        </View>
        {resumeText ? <Meta>{resumeText}</Meta> : null}
        {guidance ? (
          <ProgressSegments index={guidance.pointIndex} count={guidance.pointCount} />
        ) : null}

        {guidance && current ? (
          <TopDownMap
            map={guidance.map}
            current={current}
            uncertaintyRadiusM={guidance.uncertainty.radiusM}
            directionDeg={capturing ? undefined : guidance.guidance.directionDeg}
            height={250}
          />
        ) : (
          <Card style={{ height: 250, alignItems: 'center', justifyContent: 'center' }}>
            <Body muted>Waiting for the desktop map…</Body>
          </Card>
        )}

        {notice ? <Notice text={notice} onDismiss={clearNotice} /> : null}
        {micBlocked ? (
          <Button label="Open Settings" variant="secondary" height={44} onPress={openAppSettings} />
        ) : null}

        <Card style={{ gap: 8 }}>
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: 12,
            }}
          >
            <View style={{ flex: 1 }} accessibilityLiveRegion="polite">
              <SectionTitle>
                {capturing
                  ? 'Hold the phone still'
                  : (guidance?.guidance.text ?? 'Waiting for the desktop…')}
              </SectionTitle>
              <Body muted style={{ marginTop: 3, fontSize: 13, lineHeight: 18 }}>
                {capturing
                  ? 'Keep it at ear height until the sweep ends.'
                  : 'Keep the mic at ear height and point it at the room.'}
              </Body>
            </View>
            <View
              style={[
                glass(theme.glass.control, 20),
                { width: 40, height: 40, alignItems: 'center', justifyContent: 'center' },
              ]}
            >
              <Text style={{ color: theme.color.accentInk, fontSize: 18 }}>
                {capturing ? '◌' : '↰'}
              </Text>
            </View>
          </View>
        </Card>

        {capturing ? (
          <>
            <Card style={{ gap: 10 }}>
              <View
                style={{
                  flexDirection: 'row',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                }}
              >
                <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                  {index !== undefined ? `Measuring spot ${index}` : 'Measuring'}
                </Text>
                {secondsLeft !== null ? <Meta>{secondsLeft} s left</Meta> : null}
              </View>
              <Meter value={captureProgress / 100} accent height={8} />
              <Meta>{Math.round(captureProgress)} % · sent only to your desktop</Meta>
            </Card>
            <Button
              label="Cancel measure"
              variant="secondary"
              height={48}
              onPress={cancelCapture}
            />
            <Meta style={{ textAlign: 'center' }}>Stopping now discards this spot.</Meta>
          </>
        ) : (
          <>
            <Button
              label={waiting ? 'Getting ready…' : 'Measure here'}
              height={52}
              onPress={beginCapture}
              disabled={waiting}
            />
            <Meta style={{ textAlign: 'center' }}>
              Hold still while the sweep runs. The recording goes only to your desktop.
            </Meta>
            <Button label="Leave survey" variant="secondary" height={48} onPress={leaveSurvey} />
          </>
        )}

        <View style={{ flexDirection: 'row', gap: 8 }}>
          <MetricCard
            label="Mic level"
            value={level ? `${signed(level.dbfs)} dBFS` : '—'}
            level={level ? Math.min(1, Math.max(0, (level.dbfs + 60) / 60)) : undefined}
            note={level?.clipping ? 'clipping' : undefined}
            tone={level?.clipping ? theme.color.danger : undefined}
          />
          <MetricCard label="SNR" value={level ? `${level.snrDb} dB` : '—'} />
        </View>

        <WarningCard title="Phone mics are not reference-grade">
          Without a calibration file for this phone, the correction covers the bass, 20–350 Hz.
        </WarningCard>
      </Screen>
    )
  }

  // Consent (idle): the desktop has not asked this phone to join yet.
  const mic = micBlocked
    ? { value: 'Off. Turn it on in Settings', allowed: false }
    : micPermissionLabel(micReading)
  const online = connection === 'connected'
  const survey = online ? snapshot.survey : undefined
  const surveyReady = survey !== undefined
  /** Before this phone has recorded a spot, only the desktop knows the next one. */
  const spots = survey && survey.pointIndex > 1 ? survey : undefined
  /** A kept draft: the desktop has to open it before this phone can join. */
  const unfinished = online && !surveyReady && resume !== null && resume.active !== true
  const canJoin = connection === 'connected' && surveyReady
  const output = snapshot.output
  const outputLine = output ? `Output: ${output.name} · ${rateText(output.sampleRateHz)}` : null
  const localNetworkProven = mode === 'network' && connection === 'connected'
  return (
    <Screen>
      <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
        <Title>Calibrate</Title>
        {spots ? <Meta>{`Spot ${spots.pointIndex} of ${spots.pointCount}`}</Meta> : null}
      </View>
      {notice ? <Notice text={notice} onDismiss={clearNotice} /> : null}
      {!online ? (
        <View accessibilityLiveRegion="polite">
          <Card style={{ gap: 10 }}>
            <View style={{ gap: 3 }}>
              <SectionTitle>
                {connection === 'connecting' ? 'Reconnecting to your desktop…' : 'Desktop offline'}
              </SectionTitle>
              <Body muted style={{ fontSize: 13, lineHeight: 18 }}>
                Showing the last state from {desktopName || 'your desktop'}. Controls are off until
                it reconnects.
              </Body>
            </View>
            {retryLine ? <Meta>{retryLine}</Meta> : null}
            <Button label="Reconnect" height={44} onPress={() => void reconnect()} />
          </Card>
        </View>
      ) : null}
      {micBlocked ? (
        <Button label="Open Settings" variant="secondary" height={44} onPress={openAppSettings} />
      ) : null}
      <Text style={{ color: theme.color.ink, fontSize: 22, lineHeight: 28, fontWeight: '600' }}>
        Use your phone as the mic
      </Text>
      <Body muted>
        {surveyReady
          ? 'A desktop survey is ready. You can join it as a remote microphone. The desktop chooses the spots; this phone guides you and sends short recordings.'
          : 'This phone can be the measurement microphone for a desktop room survey.'}
      </Body>

      <WarningCard title="Phone mics are not reference-grade">
        Without a calibration file for this phone, the correction covers the bass, 20–350 Hz. You
        can stop at any time.
      </WarningCard>

      <Card style={{ gap: 6 }}>
        <Eyebrow>Permissions</Eyebrow>
        <PermissionRow
          label="Microphone"
          value={mic.value}
          tone={mic.allowed ? theme.color.live : undefined}
        />
        {localNetworkProven ? (
          <>
            <Divider />
            <PermissionRow label="Local network" value="Allowed" tone={theme.color.live} />
          </>
        ) : null}
        <Divider />
        <PermissionRow label="Motion" value="Not required" />
      </Card>

      <Card style={{ gap: 8 }}>
        <Eyebrow>Desktop survey</Eyebrow>
        {survey ? (
          <>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
              <Dot color={theme.signal.live} />
              <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                {spots ? `Spot ${spots.pointIndex} of ${spots.pointCount}` : 'Ready to join'}
              </Text>
            </View>
            {outputLine ? <Meta>{outputLine}</Meta> : null}
            {spots ? (
              <View style={{ marginTop: 4 }}>
                <Meter value={spots.pointIndex / spots.pointCount} accent />
              </View>
            ) : null}
          </>
        ) : (
          <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
            {unfinished
              ? 'A measurement is not finished. Open it on the desktop, then join from here.'
              : 'No measurement is running. Start one on the desktop, then join from here.'}
          </Body>
        )}
      </Card>

      <Footnote>Recordings go only to your desktop. Nothing is uploaded.</Footnote>

      {connection === 'connected' ? null : (
        <Meta style={{ textAlign: 'center' }}>Connect to your desktop to join.</Meta>
      )}
      <Button label="Join survey" height={52} onPress={joinSurvey} disabled={!canJoin} />
      <Meta style={{ textAlign: 'center' }}>A calibrated USB mic is always the better source.</Meta>
    </Screen>
  )
}
