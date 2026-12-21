//! Subtab links, read beside the snapshot. `TabDto` stays unchanged, so
//! clients that predate subtabs still parse every snapshot, and a host that
//! predates them answers this method as unknown, which tells a client to hide
//! subtab controls.
use crate::{methods::method, validation::*, *};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GetTabParents {}
impl Validate for GetTabParents {
    fn validate(&self) -> Result<(), ValidationError> {
        Ok(())
    }
}
method!(GetTabParents, TabParents, "getTabParents");

/// One link per visible subtab; top-level tabs are absent. A hidden parent is
/// replaced by its nearest visible ancestor, or the link is left out.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabParents {
    pub tabs: Vec<TabParent>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TabParent {
    #[serde(deserialize_with = "crate::ids::wire_id")]
    pub tab_id: TabId,
    #[serde(deserialize_with = "crate::ids::wire_id")]
    pub parent_id: TabId,
}
impl Validate for TabParents {
    fn validate(&self) -> Result<(), ValidationError> {
        ensure(self.tabs.len() <= 10000)?;
        ensure(self.tabs.iter().all(|link| link.tab_id != link.parent_id))?;
        unique(
            &self.tabs.iter().map(|link| link.tab_id).collect::<Vec<_>>(),
            10000,
        )
    }
}
