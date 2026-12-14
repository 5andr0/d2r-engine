//! Source bytes and provenance only; never World or renderer authority.
use crate::{Result, need};
use std::{
    path::{Component, Path},
    sync::Arc,
};
pub(crate) trait SceneInput {
    fn read(&self, logical: &Path) -> Result<Arc<[u8]>>;
    fn provenance(&self, logical: &Path) -> String;
    fn custody(&self, actual: &str, logical: &Path) -> Result<()>;
}
pub(crate) fn logical_path(path: &Path) -> Result<String> {
    need(
        !path.as_os_str().is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_))),
        "scene logical path",
    )?;
    Ok(path.to_string_lossy().replace('\\', "/"))
}
pub(crate) struct DiagnosticScene<'a>(pub &'a Path);
impl SceneInput for DiagnosticScene<'_> {
    fn read(&self, logical: &Path) -> Result<Arc<[u8]>> {
        logical_path(logical)?;
        let root = self.0.canonicalize()?;
        let path = root.join(logical).canonicalize()?;
        need(
            path.starts_with(&root),
            "scene diagnostic source escaped root",
        )?;
        Ok(std::fs::read(path)?.into())
    }
    fn provenance(&self, logical: &Path) -> String {
        self.0.join(logical).to_string_lossy().into_owned()
    }
    fn custody(&self, actual: &str, logical: &Path) -> Result<()> {
        logical_path(logical)?;
        need(
            Path::new(actual).canonicalize()? == self.0.join(logical).canonicalize()?,
            "actor source path differs from frame2",
        )
    }
}
