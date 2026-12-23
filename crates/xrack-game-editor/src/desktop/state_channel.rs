//! Authoring-only entry point that resolves the workspace's live XRack sources.
use super::Editor;
use crate::{GameProfile, StateConfig, StateServer};
use std::{io, net::SocketAddr, path::Path};

impl StateServer {
    pub async fn open(root: &Path, addr: SocketAddr, profile: GameProfile) -> io::Result<Self> {
        Self::open_with(root, None, addr, profile, StateConfig::default()).await
    }
    pub async fn open_with(
        root: &Path,
        level: Option<&str>,
        addr: SocketAddr,
        profile: GameProfile,
        config: StateConfig,
    ) -> io::Result<Self> {
        let editor = Editor::project_levels(root, profile, false)?;
        let name = level.unwrap_or_else(|| editor.level_name());
        let index = editor.levels.catalog.index_of(name)?;
        let (_, map) = editor
            .documents()
            .nth(index)
            .ok_or_else(|| super::invalid("Missing network level"))?;
        let session = editor
            .inspector
            .profile()
            .start_level(name, map, Default::default())?;
        Self::bind_with(addr, session, config).await
    }
}
