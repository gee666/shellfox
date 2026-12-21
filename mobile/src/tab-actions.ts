import { Alert } from 'react-native';
import type { Result, TabDto } from './shared/contracts';
import { MAX_TAB_DEPTH, type TabTree } from './shared/tab-tree';
import type { HostClient } from './client/host-client';
import { RemoteClientError } from './client/protocol';
import type { MenuAction, MenuConfig } from './ActionMenu';
import type { PromptConfig } from './Prompt';
import { canParent, moveWithinLevel } from './tab-levels';

export interface TabActionContext {
  client: HostClient;
  sessionId: string;
  /** Every tab of the session in flat order, closed ones included. */
  tabs: readonly TabDto[];
  tree: TabTree;
  /** False for a host that predates subtabs: never send it a parent. */
  subtabs: boolean;
  refresh: () => Promise<void>;
  run: (operation: () => Promise<void>) => void;
  prompt: (config: PromptConfig) => void;
  showMenu: (menu: MenuConfig) => void;
  select: (id: string) => void;
  /** Shows the level below a tab, at the child viewed there last. */
  enter: (parent: string) => void;
}

const plural = (count: number) => `${count} subtab${count === 1 ? '' : 's'}`;

/** Tab creation and the tab strip and tree node menus. */
export function tabActions(context: TabActionContext) {
  const { client, sessionId, tabs, tree, subtabs, refresh, run, prompt, showMenu, select, enter } = context;
  const checked = async (request: Promise<Result<unknown>>) => {
    const result = await request;
    if (!result.ok) throw new RemoteClientError(result.error);
    await refresh();
  };
  /** Adds a tab under `parentId`, or at the top level, and shows it. */
  const add = (profileId?: string, parentId?: string | null) => run(async () => {
    const previous = new Set(tabs.map(tab => tab.id));
    const parent = subtabs && parentId ? { parentId } : {};
    const added = await client.request('addTab', { sessionId, ...(profileId ? { profileId } : {}), ...parent });
    if (!added.ok) throw new RemoteClientError(added.error);
    const created = added.value.tabs.find(tab => !previous.has(tab.id) && tab.lifecycle !== 'closed');
    await refresh();
    if (created) select(created.id);
  });
  const chooseProfile = (parentId?: string | null) => run(async () => {
    const result = await client.request('getTerminalProfiles', {});
    if (!result.ok) throw new RemoteClientError(result.error);
    const profiles = result.value.profiles.filter(profile => profile.available && !profile.elevation);
    showMenu({
      title: 'New terminal',
      detail: 'Choose a shell on the host.',
      actions: profiles.map(profile => ({ title: profile.label, action: () => add(profile.id, parentId) })),
    });
  });
  const rename = (tab: TabDto): MenuAction => ({
    title: 'Rename',
    action: () => prompt({
      title: 'Rename terminal', label: 'Name', initial: tab.title,
      submit: title => checked(client.request('renameTab', { sessionId, tabId: tab.id, title })),
    }),
  });
  const close = (tab: TabDto): MenuAction => {
    const count = tree.descendantCount(tab.id);
    return {
      title: 'Close terminal...',
      danger: true,
      action: () => Alert.alert(
        count ? `Close ${tab.title} and its ${plural(count)}?` : 'Close remote terminal?',
        count ? 'This terminates their shells and processes on the host.' : 'This terminates the shell and its processes on the host.',
        [
          { text: 'Cancel', style: 'cancel' },
          {
            text: 'Close terminal', style: 'destructive',
            onPress: () => run(async () => {
              if (!tab.generation) throw new Error('Terminal identity is unavailable. Reconnect first.');
              await checked(client.request('closeTab', { tabId: tab.id, generation: tab.generation }));
            }),
          },
        ],
      ),
    };
  };
  const newSubtab = (tab: TabDto): MenuAction[] =>
    subtabs && canParent(tab) && tree.depth(tab.id) + 1 < MAX_TAB_DEPTH ? [{ title: 'New subtab', action: () => add(undefined, tab.id) }] : [];
  const move = (tab: TabDto, offset: -1 | 1): MenuAction[] => {
    const order = moveWithinLevel(tabs, tree, tab.id, offset);
    return order ? [{
      title: offset < 0 ? 'Move left' : 'Move right',
      action: () => run(() => checked(client.request('reorderTabs', { sessionId, tabIds: order }))),
    }] : [];
  };
  /** Long press on a tab in the strip. */
  const tabMenu = (tab: TabDto): MenuConfig => {
    const children = tree.children(tab.id);
    return {
      title: tab.title,
      detail: tab.cwd,
      actions: [
        rename(tab),
        ...newSubtab(tab),
        ...(children[0] ? [{ title: `Subtabs (${tree.descendantCount(tab.id)})`, action: () => enter(tab.id) }] : []),
        ...move(tab, -1),
        ...move(tab, 1),
        close(tab),
      ],
    };
  };
  /** Long press on a node of the tabs tree. */
  const nodeMenu = (tab: TabDto): MenuConfig => ({ title: tab.title, detail: tab.cwd, actions: [...newSubtab(tab), rename(tab), close(tab)] });
  return { add, chooseProfile, tabMenu, nodeMenu };
}
