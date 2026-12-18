import { Text, View } from 'react-native'
import { Card, Divider, Meta } from '../../components/ui'
import { useTheme } from '../../theme/ThemeProvider'
import type { SetupConfirmData } from '../../protocol/types'

export function SetupConfirmView({ data }: { data: SetupConfirmData }) {
  const { theme } = useTheme()
  const rows = (data.rows ?? []).map((row) => ({
    label: row.label ?? '',
    value: row.value ?? '',
    warn: row.warn === true,
  }))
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
