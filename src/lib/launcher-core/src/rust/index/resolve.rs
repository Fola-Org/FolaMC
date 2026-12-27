//! Which version of a project plays on a Minecraft version, and what has to
//! be installed with it.

use anyhow::{bail, ensure, Context, Result};

use super::{
    check_requirement, ContentKind, Index, Project, Version, MOD_API, PREVIOUS_GAMES, SHADER_API,
};

const MAX_STEPS: usize = 4096;
const MAX_DEPTH: usize = 32;
/// The only thing a sandboxed mod may ask for.
const KNOWN_CAPABILITY: &str = "registries";

/// A project and the version of it to install.
pub type Pick<'a> = (&'a Project, &'a Version);

impl Version {
    /// Whether it was made for `game`, or for a game whose packages of this
    /// kind carry over to it.
    pub fn targets(&self, kind: ContentKind, game: &str) -> bool {
        self.game == game || self.carries_over(kind, game)
    }

    fn carries_over(&self, kind: ContentKind, game: &str) -> bool {
        let previous = PREVIOUS_GAMES.contains(&(self.game.as_str(), game));
        previous
            && match kind {
                ContentKind::Mod => self.api == MOD_API,
                ContentKind::Modpack => false,
                _ => true,
            }
    }

    /// A native mod made for the previous game: only building it tells
    /// whether it works on `game`.
    pub fn needs_build_check(&self, kind: ContentKind, game: &str) -> bool {
        kind == ContentKind::NativeMod && self.game != game
    }
}

impl Index {
    /// Why this version itself can't be installed for `game`, if it can't.
    pub fn blocked(&self, project: &Project, version: &Version, game: &str) -> Option<String> {
        let name = &project.name;
        if let Some(reason) = self.revoked_reason(&project.id, &version.file.sha256) {
            return Some(format!("{name} was taken down: {reason}"));
        }
        if !version.targets(project.kind, game) {
            return Some(format!(
                "{name} {} is for Minecraft {}, not {game}.",
                version.version, version.game
            ));
        }
        if let Some(other) = version.capabilities.iter().find(|c| *c != KNOWN_CAPABILITY) {
            return Some(format!(
                "{name} asks for {other:?}, which FolaMC doesn't know. Update FolaMC."
            ));
        }
        if version.wasm.as_ref().is_some_and(|wasm| !wasm.loads()) {
            return Some(format!(
                "{name} {} was made for an older Horizon and no longer loads.",
                version.version
            ));
        }
        if project.kind == ContentKind::Shader && version.api != SHADER_API {
            return Some(format!(
                "{name} {} needs shader API {}, which Horizon doesn't serve.",
                version.version, version.api
            ));
        }
        None
    }

    /// The newest version that can be installed for `game` together with
    /// everything it needs.
    pub fn newest_for<'a>(&'a self, project: &'a Project, game: &str) -> Option<&'a Version> {
        project.versions.iter().find(|version| {
            self.blocked(project, version, game).is_none()
                && self
                    .install_plan(project, version, game, &|_| None)
                    .is_ok()
        })
    }

    /// The version and the mods it needs, in install order. `installed`
    /// gives the version of a project that is already there; one that is
    /// good enough stays.
    pub fn install_plan<'a>(
        &'a self,
        project: &'a Project,
        version: &'a Version,
        game: &str,
        installed: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Vec<Pick<'a>>> {
        let mut plan = Planner { index: self, game, installed, open: Vec::new(), done: Vec::new(), steps: 0 };
        plan.add(project, version)?;
        Ok(plan.done)
    }
}

struct Planner<'a, 'q> {
    index: &'a Index,
    game: &'q str,
    installed: &'q dyn Fn(&str) -> Option<String>,
    /// Chosen, with requirements still being resolved.
    open: Vec<Pick<'a>>,
    done: Vec<Pick<'a>>,
    steps: usize,
}

impl<'a> Planner<'a, '_> {
    fn add(&mut self, project: &'a Project, version: &'a Version) -> Result<()> {
        self.steps += 1;
        ensure!(
            self.steps <= MAX_STEPS && self.open.len() < MAX_DEPTH,
            "{} needs too many other mods.",
            project.name
        );
        if let Some(reason) = self.index.blocked(project, version, self.game) {
            bail!(reason);
        }
        if project.kind.is_mod() {
            self.open.push((project, version));
            let needs = self.add_needs(project, version);
            self.open.pop();
            needs?;
        }
        self.done.push((project, version));
        Ok(())
    }

    fn add_needs(&mut self, project: &'a Project, version: &'a Version) -> Result<()> {
        for need in version.requirements() {
            let missing = || format!("{} needs {} {}, which can't be installed for Minecraft {}.",
                project.name, need.id, need.version, self.game);
            let wanted = self.index.project(&need.id).with_context(missing)?;
            let fits = check_requirement(need).with_context(missing)?;

            let chosen = self.open.iter().chain(&self.done).find(|(p, _)| p.id == wanted.id);
            if let Some((_, chosen)) = chosen {
                ensure!(
                    fits(chosen),
                    "{} needs {} {}, but {} is needed too.",
                    project.name, wanted.name, need.version, chosen.version
                );
                continue;
            }
            let kept = (self.installed)(&wanted.id)
                .and_then(|v| wanted.version(&v))
                .is_some_and(&fits);
            if !kept {
                let missing = missing();
                self.add_first(wanted, &*fits).context(missing)?;
            }
        }
        Ok(())
    }

    /// Adds the newest version that fits and whose own needs can be met.
    fn add_first(&mut self, project: &'a Project, fits: &dyn Fn(&Version) -> bool) -> Result<()> {
        let mut refused = None;
        for version in project.versions.iter().filter(|v| fits(v)) {
            let done = self.done.len();
            match self.add(project, version) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    self.done.truncate(done);
                    refused.get_or_insert(e);
                }
            }
        }
        Err(refused.unwrap_or_else(|| anyhow::anyhow!("No version of {} fits.", project.name)))
    }
}
