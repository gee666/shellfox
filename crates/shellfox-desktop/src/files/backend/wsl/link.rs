use super::WslBackend;
use anyhow::{Result, bail, ensure};
use shellfox_files::{
    LinkMemory, LinkQuery, LinkResolution,
    wsl_files_ipc::{Reply, Request},
};

/// Guest folders where links were found. Each worker is a new process, so the desktop
/// keeps them. Distributions share it: a folder from another one rarely exists there.
static GUEST_LINKS: LinkMemory = LinkMemory::new();

impl WslBackend {
    pub(in crate::files::backend) fn resolve_link(
        &self,
        mut query: LinkQuery,
    ) -> Result<LinkResolution> {
        query.remembered = GUEST_LINKS.folders();
        let Reply::Link(resolution) = self.call(Request::ResolveLink(query.clone()))? else {
            bail!("Unexpected WSL link response")
        };
        match &resolution {
            LinkResolution::Found { path } => self.expected_path(path)?,
            LinkResolution::Choices { paths } => {
                ensure!(
                    paths.len() <= shellfox_files::LINK_CHOICES,
                    "WSL link choices exceed their limit"
                );
                paths.iter().try_for_each(|path| self.expected_path(path))?;
            }
            LinkResolution::Missing => {}
        }
        GUEST_LINKS.record(&query, &resolution);
        Ok(resolution)
    }
}
