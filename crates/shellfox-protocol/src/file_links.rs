//! Find the host file a relative terminal link names. See docs/files-api.md.
use crate::{methods::method, validation::*, *};
use serde::{Deserialize, Serialize};

pub const FILE_LINK_CONTEXT_LINES: usize = 64;
pub const FILE_LINK_CONTEXT_BYTES: usize = 8 * 1024;
pub const FILE_LINK_CHOICES: usize = 12;

/// The tab's directories come from the host; `context` is the visible text around
/// the link, nearest line first.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveFileLink {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::ids::optional_wire_id"
    )]
    pub session_id: Option<SessionId>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::ids::optional_wire_id"
    )]
    pub tab_id: Option<TabId>,
    pub path: String,
    pub context: Vec<String>,
}
impl Validate for ResolveFileLink {
    fn validate(&self) -> Result<(), ValidationError> {
        ensure(self.tab_id.is_none() || self.session_id.is_some())?;
        files::path(&self.path)?;
        ensure(self.context.len() <= FILE_LINK_CONTEXT_LINES)?;
        ensure(self.context.iter().map(String::len).sum::<usize>() <= FILE_LINK_CONTEXT_BYTES)?;
        self.context
            .iter()
            .try_for_each(|line| text(line, FILE_LINK_CONTEXT_BYTES))
    }
}
method!(ResolveFileLink, FileLinkResolution, "resolveFileLink");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum FileLinkResolution {
    Found {
        path: String,
    },
    /// Several files match and the text does not say which; the user picks one.
    Choices {
        paths: Vec<String>,
    },
    Missing {},
}
impl Validate for FileLinkResolution {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Found { path } => files::path(path),
            Self::Choices { paths } => {
                ensure(!paths.is_empty() && paths.len() <= FILE_LINK_CHOICES)?;
                paths.iter().try_for_each(|path| files::path(path))
            }
            Self::Missing {} => Ok(()),
        }
    }
}
