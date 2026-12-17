import React from 'react'
import { Pressable, Text, View } from 'react-native'
import { useMicrophonePermissions } from 'expo-camera'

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
import { useApp } from '../state/AppState'
import { useTheme } from '../theme/ThemeProvider'
import { micPermissionLabel } from './micPermission'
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
    setTab,
    openPair,
    notice,
    clearNotice,
  } = useApp()
  const [micPermission] = useMicrophonePermissions()

  // While the desktop drives the survey through `remote_view`, the phone is a
  // thin renderer of that view (LOCAL_PROTOCOL §7).
  if (remoteView) {
    return <RemoteSurveyScreen />
  }

  if (phase !== 'ready' || !snapshot) {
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
          <SectionTitle>The survey finished on your desktop.</SectionTitle>
          <Body muted style={{ textAlign: 'center' }}>
            Your captured points are safe. You can close this and return to Home.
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
          <Meta>{guidance ? `Point ${guidance.pointIndex} of ${guidance.pointCount}` : ''}</Meta>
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
                ? `Point ${guidance.pointIndex} captured`
                : 'Point captured'
              : 'Point rejected'}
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
                  : 'Next point'
              }
              height={52}
              onPress={nextPoint}
            />
            <Button
              label={accepted ? 'Re-do this point' : 'Re-do'}
              variant="secondary"
              height={48}
              onPress={redoPoint}
            />
          </>
        ) : (
          <Meta style={{ textAlign: 'center' }}>The next point is started on the computer.</Meta>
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
          {guidance ? (
            <Meta>{`Point ${guidance.pointIndex} of ${guidance.pointCount}`}</Meta>
          ) : null}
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

        {notice ? (
          <Pressable
            onPress={clearNotice}
            style={[
              tinted(theme, theme.signal.warning, theme.radius.tile),
              { padding: 12, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 10 },
            ]}
          >
            <Dot color={theme.signal.warning} />
            <Text style={{ color: theme.color.ink, fontSize: 13, lineHeight: 18, flex: 1 }}>
              {notice}
            </Text>
          </Pressable>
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
            <View style={{ flex: 1 }}>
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
                  {index !== undefined ? `Capturing point ${index}` : 'Capturing'}
                </Text>
                {secondsLeft !== null ? <Meta>{secondsLeft} s left</Meta> : null}
              </View>
              <Meter value={captureProgress / 100} accent height={8} />
              <Meta>{Math.round(captureProgress)} % · nothing leaves this network</Meta>
            </Card>
            <Button
              label="Cancel capture"
              variant="secondary"
              height={48}
              onPress={cancelCapture}
            />
            <Meta style={{ textAlign: 'center' }}>Stopping now discards this point.</Meta>
          </>
        ) : (
          <>
            <Button
              label={waiting ? 'Preparing capture…' : 'Capture here'}
              height={52}
              onPress={beginCapture}
              disabled={waiting}
            />
            <Meta style={{ textAlign: 'center' }}>
              Hold still while the sweep runs. Nothing leaves this network.
            </Meta>
          </>
        )}

        <View style={{ flexDirection: 'row', gap: 8 }}>
          <MetricCard
            label="Mic level"
            value={level ? `${signed(level.dbfs)} dBFS` : '—'}
            level={level ? Math.min(1, Math.max(0, (level.dbfs + 60) / 60)) : undefined}
            note={level ? (level.clipping ? 'clipping' : 'in range') : undefined}
            tone={level?.clipping ? theme.color.danger : undefined}
          />
          <MetricCard
            label="SNR"
            value={level ? `${level.snrDb} dB` : '—'}
            note={level ? 'quiet enough' : undefined}
          />
        </View>

        <WarningCard title="Phone mics are not reference-grade">
          Use a calibrated mic for correction you keep. This capture is for position and quick
          checks.
        </WarningCard>
      </Screen>
    )
  }

  // Consent (idle): the desktop has not asked this phone to join yet.
  const mic = micPermissionLabel(micPermission)
  const survey = snapshot.survey
  const surveyInfo = survey
    ? { pointIndex: survey.pointIndex, pointCount: survey.pointCount, active: true }
    : resume
      ? {
          pointIndex: resume.pointIndex,
          pointCount: resume.pointCount,
          active: resume.active === true,
        }
      : null
  const surveyReady = surveyInfo?.active === true
  const canJoin = connection === 'connected' && surveyReady
  const output = snapshot.output
  const outputLine = output
    ? `Connected to ${output.name} · ${Math.round(output.sampleRateHz / 1000)} kHz`
    : null
  const localNetworkProven = mode === 'network' && connection === 'connected'
  return (
    <Screen>
      <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
        <Title>Calibrate</Title>
        {surveyInfo ? (
          <Meta>{`Point ${surveyInfo.pointIndex} of ${surveyInfo.pointCount}`}</Meta>
        ) : null}
      </View>
      {notice ? (
        <Pressable
          onPress={clearNotice}
          style={[
            tinted(theme, theme.signal.warning, theme.radius.tile),
            { padding: 12, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 10 },
          ]}
        >
          <Dot color={theme.signal.warning} />
          <Text style={{ color: theme.color.ink, fontSize: 13, lineHeight: 18, flex: 1 }}>
            {notice}
          </Text>
        </Pressable>
      ) : null}
      <Text style={{ color: theme.color.ink, fontSize: 22, lineHeight: 28, fontWeight: '600' }}>
        Use this phone as the mic
      </Text>
      <Body muted>
        {surveyReady
          ? 'A desktop survey is ready. You can join it as a remote microphone. The desktop chooses the points; this phone guides you and sends short captures.'
          : 'This phone can be the measurement microphone for a desktop room survey.'}
      </Body>

      <WarningCard title="Phone mics are not reference-grade">
        Use a calibrated mic for correction you keep. Phone capture is best for position and quick
        checks. You can stop at any point.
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
        {surveyInfo ? (
          <>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
              {surveyReady ? <Dot color={theme.signal.live} /> : null}
              <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                Point {surveyInfo.pointIndex} of {surveyInfo.pointCount}
              </Text>
            </View>
            {outputLine ? <Meta>{outputLine}</Meta> : null}
            {surveyReady ? (
              <View style={{ marginTop: 4 }}>
                <Meter value={surveyInfo.pointIndex / surveyInfo.pointCount} accent />
              </View>
            ) : null}
          </>
        ) : (
          <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
            No measurement is running. Start one on the desktop, then join from here.
          </Body>
        )}
      </Card>

      <Footnote>Captures stay on this phone and your desktop. Nothing is uploaded.</Footnote>

      <Button label="Use anyway" height={52} onPress={joinSurvey} disabled={!canJoin} />
      <Button label="Cancel" variant="secondary" height={48} onPress={() => setTab('home')} />
      <Meta style={{ textAlign: 'center' }}>A calibrated USB mic is always the better source.</Meta>
    </Screen>
  )
}
