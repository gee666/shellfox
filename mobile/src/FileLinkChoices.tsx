import React from 'react';
import { FlatList, Pressable, Text, View } from 'react-native';
import { FileIconGlyph } from './FileIconButton';
import { Note, useUi } from './ui';

/** Host files a terminal link may name. Long paths keep their tail, where they differ. */
export function FileLinkChoices({ paths, disabled, open }: { paths: string[]; disabled: boolean; open: (path: string) => void }) {
  const { colors, styles } = useUi();
  return <View testID="files-content" collapsable={false} style={styles.grow}>
    <Note>Several files match</Note>
    <FlatList testID="files-link-choices" data={paths} keyExtractor={path => path} style={styles.grow}
      renderItem={({ item }) => <Pressable accessibilityRole="button" accessibilityLabel={`Open file ${item}`} disabled={disabled} onPress={() => open(item)}
        style={({ pressed }) => ({ width: '100%', height: 40, paddingHorizontal: 10, flexDirection: 'row', alignItems: 'center', gap: 8,
          borderBottomWidth: 0.5, borderColor: colors.line, backgroundColor: pressed ? colors.surface : colors.bg })}>
        <FileIconGlyph icon="document" color={colors.muted} />
        <Text numberOfLines={1} ellipsizeMode="head" style={{ flex: 1, minWidth: 0, color: colors.text, fontSize: 14 }}>{item}</Text>
      </Pressable>} />
  </View>;
}
