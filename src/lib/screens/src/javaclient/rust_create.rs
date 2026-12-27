//! What the create dialog asks for in Rust mode: the provider and the
//! Horizon build. The build decides the Minecraft version.

use std::sync::atomic::AtomicBool;

use super::settings::human_bytes;
use super::*;
use crate::launcher::rust::instances as rust_instances;
use crate::launcher::rust::play::signed_in_owner;
use crate::launcher::rust::release::{installed_engines, list_engine_releases};

const SUNRISE_LATER: &str = "Sunrise is coming in 0.1.3.";
/// The Minecraft version of a build that was never installed.
const UNKNOWN_GAME: &str = "Unknown";

/// One Horizon build to choose.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Build {
    pub version: String,
    /// The download's size; 0 when it can't be downloaded any more.
    pub size: u64,
    pub is_installed: bool,
    /// Known once it is installed.
    pub minecraft: Option<String>,
}

impl Build {
    fn note(&self) -> String {
        match (&self.minecraft, self.is_installed) {
            (Some(minecraft), _) => format!("Installed · Minecraft {minecraft}"),
            (None, true) => "Installed".into(),
            (None, false) => human_bytes(self.size),
        }
    }
}

/// The builds as (listed, installed) → newest first. One that is installed
/// but not listed any more is older than the listed ones.
fn merge(listed: Vec<(String, u64)>, installed: Vec<(String, Option<String>)>) -> Vec<Build> {
    let mut builds: Vec<Build> = listed
        .into_iter()
        .map(|(version, size)| Build { version, size, is_installed: false, minecraft: None })
        .collect();
    for (version, minecraft) in installed {
        match builds.iter_mut().find(|build| build.version == version) {
            Some(build) => {
                build.is_installed = true;
                build.minecraft = minecraft;
            }
            None => builds.push(Build { version, size: 0, is_installed: true, minecraft }),
        }
    }
    builds
}

struct Found {
    builds: Vec<Build>,
    error: Option<String>,
    account_error: Option<String>,
}

fn find_builds() -> Found {
    let installed = installed_engines().unwrap_or_default();
    let installed = installed
        .into_iter()
        .map(|engine| (engine.version.clone(), engine.minecraft_version().ok()))
        .collect();
    let (listed, error) = match list_engine_releases(&AtomicBool::new(false)) {
        Ok(releases) => (releases, None),
        Err(e) => (Vec::new(), Some(format!("Could not list the Horizon versions: {e:#}"))),
    };
    let listed = listed.into_iter().map(|r| (r.version, r.size)).collect();
    Found {
        builds: merge(listed, installed),
        error,
        account_error: signed_in_owner().err().map(|e| e.to_string()),
    }
}

/// The Rust side of the create dialog, also used to change an instance's build.
#[derive(Default)]
pub(super) struct RustCreate {
    is_sunrise: bool,
    /// Empty: the newest.
    pub version: String,
    pub builds: Vec<Build>,
    pub is_loading: bool,
    error: Option<String>,
    account_error: Option<String>,
}

impl RustCreate {
    fn selected(&self) -> Option<&Build> {
        self.builds
            .iter()
            .find(|build| build.version == self.version)
            .or_else(|| self.builds.first())
    }

    pub(super) fn selected_version(&self) -> String {
        self.selected().map(|build| build.version.clone()).unwrap_or_default()
    }

    /// The version picker's rows.
    pub(super) fn choices(&self, filter: &str) -> Vec<(String, String)> {
        self.builds
            .iter()
            .filter(|build| build.version.to_lowercase().contains(filter))
            .map(|build| (build.version.clone(), build.note()))
            .collect()
    }

    /// The Minecraft version to store for an instance on `version`.
    pub(super) fn minecraft_of(&self, version: &str) -> String {
        self.builds
            .iter()
            .find(|build| build.version == version)
            .and_then(|build| build.minecraft.clone())
            .unwrap_or_else(|| UNKNOWN_GAME.into())
    }

    fn button_label(&self) -> String {
        match self.selected() {
            Some(build) => format!("{} · {}", build.version, build.note()),
            None if self.is_loading => "Loading the Horizon versions…".into(),
            None => "No version found".into(),
        }
    }

    /// What the page says below the version, and is it an error?
    fn note(&self) -> (String, bool) {
        if self.is_sunrise {
            return (SUNRISE_LATER.into(), false);
        }
        if let Some(error) = self.account_error.as_ref().or(self.error.as_ref()) {
            return (error.clone(), true);
        }
        let note = match self.selected() {
            Some(build) if build.is_installed => {
                "This version is on this computer already. Missing game files are downloaded \
                 after you create the instance."
            }
            _ => {
                "Horizon decides the Minecraft version. It and the game files are downloaded \
                 after you create the instance."
            }
        };
        (note.into(), false)
    }

    /// The build to create an instance on, or why there is none.
    fn creatable(&self) -> Result<Build, String> {
        if self.is_sunrise {
            return Err(SUNRISE_LATER.into());
        }
        self.selected().cloned().ok_or_else(|| {
            let missing = if self.is_loading {
                "The Horizon versions are still loading."
            } else {
                "There is no Horizon version to use. Check your connection and try again."
            };
            missing.into()
        })
    }
}

fn default_name(version: &str) -> String {
    let date = version.strip_prefix("nightly-").and_then(|rest| rest.get(..10));
    format!("Horizon {}", date.unwrap_or(version))
}

impl JavaClientView {
    pub(super) fn load_rust_builds(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.rust.is_loading {
            return;
        }
        self.dialogs.rust.is_loading = true;
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { find_builds() }).await;
            let _ = this.update(cx, |this, cx| {
                let rust = &mut this.dialogs.rust;
                rust.is_loading = false;
                rust.builds = found.builds;
                rust.error = found.error;
                rust.account_error = found.account_error;
                this.dialogs.version_choices_dirty = true;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn submit_rust_instance(&mut self, cx: &mut Context<Self>) {
        let build = match self.dialogs.rust.creatable() {
            Ok(build) => build,
            Err(reason) => {
                self.dialogs.status = Some(reason);
                self.dialogs.status_error = true;
                cx.notify();
                return;
            }
        };
        let typed = self
            .dialogs
            .name_input
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_string())
            .filter(|name| !name.is_empty());
        let cfg = rust_instances::new_config(
            &typed.unwrap_or_else(|| default_name(&build.version)),
            &self.dialogs.rust.minecraft_of(&build.version),
            &build.version,
            self.dialogs.icon_seed,
        );
        self.choose_destination(cfg, cx);
    }

    pub(super) fn render_rust_providers(&self, cx: &mut Context<Self>) -> Div {
        let chips = [("Horizon", false), ("Sunrise", true)].map(|(label, is_sunrise)| {
            let view = cx.entity().downgrade();
            FilterChip::new(format!("rust-provider-{label}"), label)
                .selected(self.dialogs.rust.is_sunrise == is_sunrise)
                .on_toggle(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.dialogs.rust.is_sunrise = is_sunrise;
                        this.dialogs.status = None;
                        cx.notify();
                    });
                })
        });
        div().flex().flex_row().flex_wrap().gap(rem(8.0)).children(chips)
    }

    pub(super) fn rust_version_label(&self) -> String {
        self.dialogs.rust.button_label()
    }

    pub(super) fn render_rust_note(&self) -> Div {
        let (note, is_error) = self.dialogs.rust.note();
        div().children(dialogs::status_line(Some(note), is_error))
    }
}

#[cfg(test)]
mod tests {
    use super::{default_name, merge, RustCreate};

    fn builds() -> RustCreate {
        RustCreate {
            builds: merge(
                vec![("nightly-2026-12-26-b".into(), 5), ("nightly-2026-12-25-a".into(), 5)],
                vec![
                    ("nightly-2026-12-25-a".into(), Some("26.4.1".into())),
                    ("nightly-2026-12-01-z".into(), None),
                ],
            ),
            ..Default::default()
        }
    }

    #[test]
    fn installed_builds_are_marked_and_kept_when_unlisted() {
        let rows = builds().choices("");

        let versions: Vec<&str> = rows.iter().map(|(version, _)| version.as_str()).collect();
        assert_eq!(
            versions,
            ["nightly-2026-12-26-b", "nightly-2026-12-25-a", "nightly-2026-12-01-z"]
        );
        assert_eq!(rows[1].1, "Installed · Minecraft 26.4.1");
        assert_eq!(rows[2].1, "Installed");
        assert_eq!(builds().choices("12-01").len(), 1);
    }

    #[test]
    fn the_newest_is_chosen_until_the_player_picks_one() {
        let mut create = builds();
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(create.minecraft_of("nightly-2026-12-26-b"), "Unknown");

        create.version = "nightly-2026-12-25-a".into();
        assert_eq!(create.creatable().unwrap().version, "nightly-2026-12-25-a");
        assert_eq!(create.minecraft_of("nightly-2026-12-25-a"), "26.4.1");
    }

    #[test]
    fn sunrise_and_an_empty_list_create_nothing() {
        let mut create = builds();
        create.is_sunrise = true;
        assert!(create.creatable().unwrap_err().contains("0.1.3"));

        assert!(RustCreate::default().creatable().is_err());
    }

    #[test]
    fn an_unnamed_instance_is_called_after_its_date() {
        assert_eq!(default_name("nightly-2026-12-25-0342a42"), "Horizon 2026-12-25");
        assert_eq!(default_name("custom"), "Horizon custom");
    }
}
