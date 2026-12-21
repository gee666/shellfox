import React from 'react';
import { Pressable, ScrollView, Text, View } from 'react-native';
import type { TabDto } from './shared/contracts';
import type { TabTree } from './shared/tab-tree';
import { tabDot } from './shared/terminal-status';
import { FileIconGlyph, type FileIcon } from './FileIconButton';
import { StatusIndicator, useStatusColors } from './StatusIndicator';
import { subtreeDot } from './tab-levels';
import { useUi } from './ui';

export interface TabViewProps {
  tree: TabTree;
  tabs: ReadonlyMap<string, TabDto>;
  active: string | null;
  busy: Readonly<Record<string, boolean>>;
  /** Metadata from an older connection: dots show loading. */
  loading: boolean;
  select: (id: string) => void;
  /** Shows a level below `parent`, at the child viewed there last. */
  enter: (parent: string) => void;
  manage: (id: string) => void;
}

/** The active tab's level. Below the top level it starts with To top and, two levels down, Up. */
export function TabStrip({ tree, tabs, active, busy, loading, select, enter, manage }: TabViewProps) {
  const { colors } = useUi();
  const level = active === null ? tree.children(null) : tree.siblings(active);
  const parent = active === null ? null : tree.parent(active);
  const title = (id: string) => tabs.get(id)?.title ?? '';
  return (
    <View style={{ flexDirection: 'row', borderBottomWidth: 1, borderColor: colors.line }}>
      {active !== null && parent !== null && <NavButton icon="back" accent label={`Back to ${title(tree.root(active))}`} onPress={() => select(tree.root(active))} />}
      {active !== null && parent !== null && tree.depth(active) >= 2 && <NavButton icon="up" label={`Up to ${title(parent)}`} onPress={() => select(parent)} />}
      <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={{ paddingHorizontal: 8 }}>
        {level.map(id => {
          const tab = tabs.get(id);
          if (!tab) return null;
          const selected = active === id;
          const indicator = tabDot(tab, busy[id]);
          const children = tree.children(id);
          return (
            <View key={id} style={{ flexDirection: 'row', alignItems: 'center', borderBottomWidth: 2, borderColor: selected ? colors.accent : 'transparent' }}>
              <Pressable
                accessibilityRole="tab"
                accessibilityLabel={tab.title}
                accessibilityState={{ selected }}
                onPress={() => select(id)}
                onLongPress={() => manage(id)}
                style={{ paddingLeft: 12, paddingRight: children[0] ? 4 : 12, paddingVertical: 10, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 7 }}
              >
                <StatusIndicator kind={indicator.kind} loading={loading} label={loading ? 'Loading terminal' : indicator.title} />
                <Text style={{ color: selected ? colors.text : colors.muted }}>{tab.title}</Text>
              </Pressable>
              {children[0] && <SubtabBadge tree={tree} id={id} tabs={tabs} busy={busy} title={tab.title} open={() => enter(id)} />}
            </View>
          );
        })}
      </ScrollView>
    </View>
  );
}

function NavButton({ icon, label, accent = false, onPress }: { icon: FileIcon; label: string; accent?: boolean; onPress: () => void }) {
  const { colors } = useUi();
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={label} onPress={onPress}
      style={({ pressed }) => ({ width: 44, height: 44, alignItems: 'center', justifyContent: 'center', opacity: pressed ? 0.65 : 1 })}>
      <FileIconGlyph icon={icon} color={accent ? colors.accent : colors.text} />
    </Pressable>
  );
}

/** Descendant count, tinted by the most urgent descendant. Tapping enters the children level. */
function SubtabBadge({ tree, id, tabs, busy, title, open }: {
  tree: TabTree; id: string; tabs: ReadonlyMap<string, TabDto>; busy: Readonly<Record<string, boolean>>; title: string; open: () => void;
}) {
  const statusColors = useStatusColors();
  const count = tree.descendantCount(id);
  const dot = subtreeDot(tree, id, tabs, busy);
  const tint = statusColors[dot.kind];
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={`${title} subtabs (${count})`} accessibilityHint={dot.title}
      onPress={open}
      style={({ pressed }) => ({ minHeight: 44, minWidth: 44, paddingRight: 8, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 2, opacity: pressed ? 0.65 : 1 })}>
      <FileIconGlyph icon="tree" color={tint} />
      <Text style={{ color: tint, fontSize: 12 }}>{count}</Text>
    </Pressable>
  );
}
