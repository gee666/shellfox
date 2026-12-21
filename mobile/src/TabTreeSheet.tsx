import React from 'react';
import { Modal, Pressable, ScrollView, Text, View } from 'react-native';
import { tabDot } from './shared/terminal-status';
import { FileIconButton } from './FileIconButton';
import { StatusIndicator } from './StatusIndicator';
import { treeRows, type TreeRow } from './tab-levels';
import type { TabViewProps } from './TabStrip';
import { useUi } from './ui';

const INDENT = 18;
const ROW = 44;

/** The current top-level tab's tree as an indented diagram. Tap shows a tab; long press opens its menu. */
export function TabTreeSheet({ tree, tabs, active, busy, loading, select, manage, close }: TabViewProps & { close: () => void }) {
  const { colors, styles } = useUi();
  const root = active === null ? tree.children(null)[0] ?? null : tree.root(active);
  return (
    <Modal transparent visible animationType="fade" onRequestClose={close}>
      <Pressable accessibilityLabel="Close tabs tree" onPress={close}
        style={{ flex: 1, justifyContent: 'flex-end', backgroundColor: colors.backdrop }}>
        <Pressable accessibilityViewIsModal onPress={() => undefined} style={[styles.card, { maxHeight: '80%', gap: 4 }]}>
          <View style={styles.row}>
            <Text numberOfLines={1} style={[styles.label, styles.grow]}>{root === null ? 'Tabs' : tabs.get(root)?.title}</Text>
            <FileIconButton icon="close" label="Close" onPress={close} />
          </View>
          <ScrollView>
            {root !== null && treeRows(tree, root).map(row => {
              const tab = tabs.get(row.id);
              if (!tab) return null;
              const selected = row.id === active;
              const dot = tabDot(tab, busy[row.id]);
              const count = tree.descendantCount(row.id);
              return (
                <View key={row.id} style={{ flexDirection: 'row', height: ROW }}>
                  <Connectors row={row} color={colors.line} />
                  <Pressable accessibilityRole="button" accessibilityLabel={tab.title} accessibilityState={{ selected }}
                    accessibilityHint="Long press for actions" onPress={() => select(row.id)} onLongPress={() => manage(row.id)}
                    style={({ pressed }) => ({ flexShrink: 1, marginVertical: 4, paddingHorizontal: 10, flexDirection: 'row', alignItems: 'center', gap: 7,
                      borderWidth: 1, borderRadius: 4, borderColor: selected ? colors.accent : colors.line, opacity: pressed ? 0.65 : 1 })}>
                    <StatusIndicator kind={dot.kind} loading={loading} label={loading ? 'Loading terminal' : dot.title} />
                    <Text numberOfLines={1} style={{ flexShrink: 1, color: selected ? colors.text : colors.muted }}>{tab.title}</Text>
                    {count > 0 && <Text style={{ color: colors.muted, fontSize: 12 }}>{count}</Text>}
                  </Pressable>
                </View>
              );
            })}
          </ScrollView>
        </Pressable>
      </Pressable>
    </Modal>
  );
}

/** Pass-through lines for open ancestor levels, then this row's elbow. */
function Connectors({ row, color }: { row: TreeRow; color: string }) {
  const line = { position: 'absolute' as const, left: INDENT / 2, width: 1, backgroundColor: color };
  return <>
    {row.guides.map((open, index) => <View key={index} style={{ width: INDENT }}>{open && <View style={[line, { top: 0, bottom: 0 }]} />}</View>)}
    {row.depth > 0 && <View style={{ width: INDENT }}>
      <View style={[line, { top: 0, height: row.more ? ROW : ROW / 2 }]} />
      <View style={{ position: 'absolute', left: INDENT / 2, right: 0, top: ROW / 2, height: 1, backgroundColor: color }} />
    </View>}
  </>;
}
