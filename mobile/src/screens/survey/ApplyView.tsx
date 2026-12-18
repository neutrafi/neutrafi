import { Text, View } from 'react-native'
import { Card, Divider, Dot, StatusBadge, tinted } from '../../components/ui'
import { useTheme } from '../../theme/ThemeProvider'
import type { ApplyData } from '../../protocol/types'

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

export function ApplyView({ data }: { data: ApplyData }) {
  const { theme } = useTheme()
  const status = data.status ?? 'saving'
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
