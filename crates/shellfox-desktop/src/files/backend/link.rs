//! Which file a relative terminal link means, asked of the backend that owns the tab.
use super::{DocumentBackend, Target};
use crate::files::terminal_links::LinkLookup;
use anyhow::Result;
use shellfox_files::{LinkQuery, LinkResolution};

impl DocumentBackend {
    /// `searched` is the link joined to the tab's folder. It is opened as before when the
    /// backend finds nothing or cannot search, as an older peer host cannot.
    pub(in crate::files) async fn lookup_link(
        &self,
        searched: &str,
        lookup: &LinkLookup,
    ) -> Result<Target> {
        match self.resolve_link(lookup).await {
            Ok(LinkResolution::Found { path }) => self.lookup_path(&path).await,
            Ok(LinkResolution::Choices { paths }) => Ok(Target::Choices {
                searched: searched.into(),
                paths,
            }),
            Ok(LinkResolution::Missing) | Err(_) => self.lookup_path(searched).await,
        }
    }

    async fn resolve_link(&self, lookup: &LinkLookup) -> Result<LinkResolution> {
        let query = LinkQuery {
            path: lookup.path.clone(),
            directories: lookup.directories.clone(),
            remembered: Vec::new(),
            context: lookup.context.clone(),
        };
        match self {
            Self::Local(local) => Ok(local.service.resolve_link(&query)?),
            #[cfg(windows)]
            Self::Wsl(backend) => backend.resolve_link(query),
            Self::Peer(peer) => peer.resolve_link(lookup.peer_tab, query).await,
        }
    }
}
