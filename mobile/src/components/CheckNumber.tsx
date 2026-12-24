import { Text } from 'react-native'

import type { CheckQuestion } from '../state/useCheckNumber'
import { useTheme } from '../theme/ThemeProvider'
import { useAnnouncement } from './Notice'
import { Body, Button, Card } from './ui'

/** Asks whether the computer shows the same number, then waits for the computer. */
export function CheckNumber({
  question: { number, confirmed },
  onAnswer,
}: {
  question: CheckQuestion
  onAnswer: (same: boolean) => void
}) {
  const { theme } = useTheme()
  const text = confirmed
    ? 'Now allow this phone on the computer.'
    : 'Does the computer show this number?'
  // Digit by digit, so a screen reader does not read two amounts.
  const spoken = number.split('').join(' ')
  useAnnouncement(confirmed ? text : `${text} ${spoken}`)
  return (
    <Card style={{ gap: 14 }}>
      <Text
        testID="pair-check-number"
        accessibilityLabel={spoken}
        maxFontSizeMultiplier={1.5}
        style={{
          color: theme.color.ink,
          fontFamily: theme.font.sans,
          fontSize: 40,
          fontWeight: '600',
          fontVariant: ['tabular-nums'],
          textAlign: 'center',
        }}
      >
        {`${number.slice(0, 3)} ${number.slice(3)}`}
      </Text>
      <Body live style={{ textAlign: 'center' }}>
        {text}
      </Body>
      {confirmed ? null : (
        <>
          <Button
            label="Yes, same number"
            height={52}
            onPress={() => onAnswer(true)}
            testID="pair-check-yes"
          />
          <Button
            label="No"
            variant="secondary"
            height={52}
            onPress={() => onAnswer(false)}
            testID="pair-check-no"
          />
        </>
      )}
    </Card>
  )
}
