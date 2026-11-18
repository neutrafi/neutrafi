import React, { useRef, useState } from 'react';
import { Pressable, StyleSheet, Text, TextInput, View } from 'react-native';

import { useTheme } from '../theme/ThemeProvider';

/** Six boxes backed by one hidden numeric input. */
export function CodeInput({
  value,
  onChange,
  autoFocus = false,
}: {
  value: string;
  onChange: (next: string) => void;
  autoFocus?: boolean;
}) {
  const { theme } = useTheme();
  const inputRef = useRef<React.ComponentRef<typeof TextInput>>(null);
  const [focused, setFocused] = useState(false);
  const digits = value.padEnd(6, ' ').slice(0, 6).split('');

  return (
    <Pressable
      accessibilityLabel="Six-digit pairing code"
      onPress={() => inputRef.current?.focus()}
      style={styles.row}
    >
      {digits.map((digit, index) => {
        const active = focused && index === Math.min(value.length, 5);
        return (
          <View
            key={`digit-${index}`}
            style={[
              styles.box,
              {
                borderColor: active ? theme.color.focus : theme.color.borderStrong,
                backgroundColor: theme.color.raised,
                borderRadius: theme.radius.control,
              },
            ]}
          >
            <Text style={{ color: theme.color.ink, fontFamily: theme.font.mono, fontSize: 21 }}>
              {digit.trim()}
            </Text>
          </View>
        );
      })}
      <TextInput
        ref={inputRef}
        value={value}
        onChangeText={(next) => onChange(next.replace(/[^0-9]/g, '').slice(0, 6))}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        keyboardType="number-pad"
        textContentType="oneTimeCode"
        autoComplete="one-time-code"
        autoFocus={autoFocus}
        maxLength={6}
        style={styles.hidden}
        accessibilityLabel="Pairing code"
      />
    </Pressable>
  );
}

const styles = StyleSheet.create({
  row: {
    flexDirection: 'row',
    gap: 8,
    alignItems: 'center',
  },
  box: {
    flex: 1,
    height: 52,
    borderWidth: 1,
    alignItems: 'center',
    justifyContent: 'center',
  },
  hidden: {
    position: 'absolute',
    opacity: 0.01,
    width: 1,
    height: 1,
    left: 0,
    bottom: 0,
  },
});
