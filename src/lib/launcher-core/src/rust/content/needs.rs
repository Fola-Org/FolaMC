//! What comes along with an install, and what stops working after a removal.

use anyhow::{Context, Result};

use super::{find_installed, instance_config, instance_dir, installed, pick_version, plan_install};
use super::InstallRequest;
use crate::rust::index::Index;

/// One file an install would put in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedContent {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Runs with full access to the computer: ask before `allow_native`.
    pub native: bool,
    pub signed: bool,
}

/// What `install_blocking` would install for `request`, in the same order,
/// or why it can't.
pub fn plan_blocking(
    index: &Index,
    rel: &str,
    request: &InstallRequest,
) -> Result<Vec<PlannedContent>> {
    let instance = instance_dir(rel)?;
    let game_version = instance_config(&instance)?.game_version;
    let project = index
        .project(request.id)
        .with_context(|| format!("{} is not in the Horizon index.", request.id))?;
    let version = pick_version(index, project, request.version, &game_version)?;
    let plan = plan_install(index, &instance, project, version, &game_version, request)?;
    Ok(plan
        .into_iter()
        .map(|(project, version)| PlannedContent {
            id: project.id.clone(),
            name: project.name.clone(),
            version: version.version.clone(),
            native: project.is_native(),
            signed: project.is_signed(),
        })
        .collect())
}

/// The names of the mods in the instance that need the mod `file`, by what
/// their own manifests say. Empty for packs.
pub fn dependents_blocking(rel: &str, file: &str) -> Result<Vec<String>> {
    let instance = instance_dir(rel)?;
    let item = find_installed(&instance, file)?;
    let Some(id) = item.id.filter(|_| item.kind.is_mod()) else {
        return Ok(Vec::new());
    };
    let game = instance.join("minecraft");
    let others = installed::list(&instance)?
        .into_iter()
        .filter(|other| other.kind.is_mod() && other.file != file);
    Ok(others
        .filter(|other| {
            installed::read_mod(&game.join(&other.file))
                .is_ok_and(|info| info.required_ids().contains(&id.as_str()))
        })
        .map(|other| other.name)
        .collect())
}
