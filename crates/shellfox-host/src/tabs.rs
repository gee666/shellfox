use crate::{now, sessions::ensure_not_prepared, storage::Data, *};
use std::collections::HashSet;
pub(crate) fn default_title(ordinal: u32) -> String {
    format!("Shell {}", u64::from(ordinal) + 1)
}

impl Host {
    pub fn add_tab(&self, id: SessionId, input: AddTab) -> Result<Snapshot> {
        self.add_tab_titled(id, input, None)
    }
    /// Untitled tabs get `default_title` instead of "Shell N"; the process title
    /// may still replace it. Administrator tabs use their profile label.
    pub fn add_tab_with_default_title(
        &self,
        id: SessionId,
        input: AddTab,
        default_title: &str,
    ) -> Result<Snapshot> {
        validation::title(default_title)?;
        self.add_tab_titled(id, input, Some(default_title.to_owned()))
    }
    fn add_tab_titled(
        &self,
        id: SessionId,
        input: AddTab,
        fallback: Option<String>,
    ) -> Result<Snapshot> {
        if let Some(title) = &input.title {
            validation::title(title)?;
        }
        if let Some(cwd) = &input.cwd {
            validation::cwd(cwd)?;
        }
        self.update(ChangeReason::Sessions, move |data, registry| {
            let parents = Vec::from_iter(input.parent_id);
            ensure_not_prepared(registry, &parents, Some(id))?;
            let session = data.session_mut(id)?;
            let parent_cwd = subtab_parent(session, input.parent_id, &input.profile_id)?
                .map(|parent| parent.cwd.clone());
            let tab_id = TabId::new();
            let ordinal = u32::try_from(session.tabs.len())
                .map_err(|_| Error::new(ErrorCode::Validation, "Too many tabs."))?;
            let use_process_title = input.title.is_none();
            let title = input.title.or(fallback).unwrap_or_else(|| {
                let occupied: HashSet<_> =
                    session.tabs.iter().map(|tab| tab.title.as_str()).collect();
                let mut number = u64::from(ordinal) + 1;
                let mut title = default_title(ordinal);
                while occupied.contains(title.as_str()) {
                    number += 1;
                    title = format!("Shell {number}");
                }
                title
            });
            let created_at = now();
            session.tabs.push(Tab {
                id: tab_id,
                session_id: id,
                title,
                use_process_title,
                cwd: input
                    .cwd
                    .or(parent_cwd)
                    .unwrap_or_else(|| session.cwd.clone()),
                ordinal,
                parent_id: input.parent_id,
                created_at: created_at.clone(),
                wsl_launch: WslLaunchBinding::for_new_tab(&input.profile_id),
                profile_id: input.profile_id,
            });
            session.updated_at = created_at;
            data.select(id, Some(tab_id));
            Ok(true)
        })
    }
    pub fn rename_tab(&self, id: TabId, title: &str) -> Result<Snapshot> {
        validation::title(title)?;
        self.update(ChangeReason::Sessions, |data, _| {
            let tab = data.tab_mut(id)?;
            if tab.title == title && !tab.use_process_title {
                return Ok(false);
            }
            tab.title = title.into();
            tab.use_process_title = false;
            Ok(true)
        })
    }
    pub fn reorder_tabs(&self, id: SessionId, tab_ids: &[TabId]) -> Result<Snapshot> {
        self.update(ChangeReason::Sessions, |data, _| {
            let session = data.session_mut(id)?;
            let wanted: HashSet<_> = tab_ids.iter().copied().collect();
            validation::ensure(
                tab_ids.len() == session.tabs.len()
                    && wanted.len() == tab_ids.len()
                    && session.tabs.iter().all(|t| wanted.contains(&t.id)),
                "Expected a complete tab permutation.",
            )?;
            if session
                .tabs
                .iter()
                .map(|t| t.id)
                .eq(tab_ids.iter().copied())
            {
                return Ok(false);
            }
            session
                .tabs
                .sort_by_key(|t| tab_ids.iter().position(|id| *id == t.id));
            for (ordinal, tab) in session.tabs.iter_mut().enumerate() {
                tab.ordinal = ordinal as u32;
            }
            Ok(true)
        })
    }
    pub fn select_tab(&self, id: TabId) -> Result<Snapshot> {
        self.update(ChangeReason::Sessions, |data, _| {
            let tab = data.tab(id)?;
            let selection = Selection {
                session_id: Some(tab.session_id),
                tab_id: Some(id),
            };
            let changed = data.state.selection != selection;
            data.state.selection = selection;
            Ok(changed)
        })
    }
    /// Closes a tab and its subtabs when none of them has a running terminal.
    pub fn close_tab(&self, id: TabId) -> Result<Snapshot> {
        self.update(ChangeReason::Sessions, |data, registry| {
            let session = data.session(data.tab(id)?.session_id)?;
            let tabs = session.tab_tree().subtree(id);
            if tabs.iter().any(|tab| registry.live.contains_key(tab)) {
                return Err(Error::new(
                    ErrorCode::CleanupRequired,
                    "Clean up the owned terminal before closing this tab.",
                ));
            }
            ensure_not_prepared(registry, &tabs, Some(session.id))?;
            remove_tabs(data, &tabs)?;
            Ok(true)
        })
    }
}

/// The tab a new tab of `profile` would be a subtab of, after checking that it
/// may have one.
pub(crate) fn subtab_parent<'a>(
    session: &'a Session,
    parent: Option<TabId>,
    profile: &ProfileId,
) -> Result<Option<&'a Tab>> {
    let Some(parent) = parent else {
        return Ok(None);
    };
    let tab = session
        .tabs
        .iter()
        .find(|tab| tab.id == parent)
        .ok_or_else(|| {
            Error::new(
                ErrorCode::Validation,
                "The parent tab is not in this session.",
            )
        })?;
    validation::ensure(
        !profile.is_automation() && !tab.profile_id.is_automation(),
        "Automation tabs cannot have subtabs.",
    )?;
    validation::ensure(
        session.tab_tree().depth(parent) + 1 < MAX_TAB_DEPTH,
        "Subtabs cannot nest any deeper.",
    )?;
    Ok(Some(tab))
}

/// Removes `ids`, all from one session. A kept tab whose parent goes hangs
/// from its nearest kept ancestor, keeping its flat position. A selected tab
/// that goes hands the selection to its successor in the old tree.
pub(crate) fn remove_tabs(data: &mut Data, ids: &[TabId]) -> Result<()> {
    let Some(&first) = ids.first() else {
        return Ok(());
    };
    let session_id = data.tab(first)?.session_id;
    let selected = data.state.selection.tab_id;
    let session = data.session_mut(session_id)?;
    let tree = session.tab_tree();
    let gone = |tab: TabId| ids.contains(&tab);
    let kept = tree.visible(|tab| !gone(tab));
    let successor = selected
        .filter(|&tab| gone(tab))
        .and_then(|tab| tree.successor(tab, |tab| !gone(tab)));
    session.tabs.retain(|tab| !gone(tab.id));
    for (ordinal, tab) in session.tabs.iter_mut().enumerate() {
        tab.ordinal = ordinal as u32;
        tab.parent_id = kept.parent(tab.id);
    }
    session.updated_at = now();
    if let Some(next) = successor {
        data.select(session_id, Some(next));
    }
    data.repair_selection();
    Ok(())
}
