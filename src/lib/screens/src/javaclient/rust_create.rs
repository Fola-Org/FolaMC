//! What the create dialog asks for in Rust mode: the provider, the
//! Minecraft version and the Horizon build. Each Horizon build plays one
//! Minecraft version — read from the build's lock file, in the repository
//! before the build is installed — so the Minecraft version narrows the
//! builds, and the build is the one that gets downloaded.

use std::sync::atomic::AtomicBool;

use super::settings::human_bytes;
use super::*;
use crate::launcher::rust::instances as rust_instances;
use crate::launcher::rust::play::signed_in_owner;
use crate::launcher::rust::release::{
    installed_engines, list_engine_releases, minecraft_versions,
};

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
    /// The Minecraft version it plays: from the installed build's lock file,
    /// or from the repository's at its commit before that.
    pub minecraft: Option<String>,
}

impl Build {
    /// The build without its Minecraft version (shown beside it): the
    /// download's size, or that it is installed.
    fn size_note(&self) -> String {
        if self.is_installed {
            "Installed".into()
        } else {
            human_bytes(self.size)
        }
    }

    fn note(&self) -> String {
        match (&self.minecraft, self.is_installed) {
            (Some(minecraft), true) => format!("Installed · Minecraft {minecraft}"),
            (Some(minecraft), false) => {
                format!("Minecraft {minecraft} · {}", human_bytes(self.size))
            }
            (None, true) => "Installed".into(),
            (None, false) => human_bytes(self.size),
        }
    }
}

/// Whether Minecraft version `a` sorts after `b`: `26.4.1` after `26.4`
/// after `26.3` (the numbers compared piece by piece); a version that is
/// not dotted numbers sorts after those, by text.
pub(super) fn minecraft_newer(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let numbers = |v: &str| -> Option<Vec<u64>> {
        v.split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<u64>>>()
            .filter(|parts| !parts.is_empty())
    };
    match (numbers(a), numbers(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

/// The Minecraft versions the builds play, newest first.
pub(super) fn minecraft_choices_of(builds: &[Build]) -> Vec<String> {
    let mut versions: Vec<String> = builds
        .iter()
        .filter_map(|build| build.minecraft.clone())
        .collect();
    // Newest first: `a` goes before `b` when `b` is not newer than it.
    versions.sort_by(|a, b| minecraft_newer(b, a));
    versions.dedup();
    versions
}

/// The builds as (listed, with its Minecraft version; installed) → newest
/// first. One that is installed but not listed any more is older than the
/// listed ones.
fn merge(
    listed: Vec<(String, u64, Option<String>)>,
    installed: Vec<(String, Option<String>)>,
) -> Vec<Build> {
    let mut builds: Vec<Build> = listed
        .into_iter()
        .map(|(version, size, minecraft)| Build {
            version,
            size,
            is_installed: false,
            minecraft,
        })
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
    let cancel = AtomicBool::new(false);
    let (listed, error) = match list_engine_releases(&cancel) {
        Ok(releases) => {
            // Each build's Minecraft version, from the repository's lock
            // file at the build's commit (remembered on disk after the
            // first read).
            let versions = minecraft_versions(&releases, &cancel);
            let listed = releases
                .into_iter()
                .zip(versions)
                .map(|(release, minecraft)| (release.version, release.size, minecraft))
                .collect();
            (listed, None)
        }
        Err(e) => (Vec::new(), Some(format!("Could not list the Horizon versions: {e:#}"))),
    };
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
    /// The Minecraft version the build must play; empty: any (the newest).
    pub minecraft: String,
    /// Empty: the newest build of that version.
    pub version: String,
    pub builds: Vec<Build>,
    pub is_loading: bool,
    error: Option<String>,
    account_error: Option<String>,
    /// Whether the Minecraft version menu under the version control is open.
    pub minecraft_menu_open: bool,
}

impl RustCreate {
    /// The builds the choice is among: those playing the chosen Minecraft
    /// version (all of them when none is chosen, or when none plays it).
    fn candidates(&self) -> Vec<&Build> {
        let matching: Vec<&Build> = self
            .builds
            .iter()
            .filter(|build| self.minecraft.is_empty() || build.minecraft.as_deref() == Some(self.minecraft.as_str()))
            .collect();
        if matching.is_empty() {
            self.builds.iter().collect()
        } else {
            matching
        }
    }

    /// The Minecraft versions to choose from, newest first.
    pub(super) fn minecraft_choices(&self) -> Vec<String> {
        minecraft_choices_of(&self.builds)
    }

    /// Choose the Minecraft version: the build becomes the newest one
    /// that plays it.
    pub(super) fn pick_minecraft(&mut self, minecraft: &str) {
        self.minecraft = minecraft.to_string();
        self.version = self
            .candidates()
            .into_iter()
            .next()
            .map(|build| build.version.clone())
            .unwrap_or_default();
    }

    /// What the control shows for the Minecraft version.
    pub(super) fn minecraft_label(&self) -> String {
        if self.minecraft.is_empty() {
            match self.selected().and_then(|build| build.minecraft.as_deref()) {
                Some(version) => format!("Minecraft {version}"),
                None => "Minecraft version".into(),
            }
        } else {
            format!("Minecraft {}", self.minecraft)
        }
    }

    fn selected(&self) -> Option<&Build> {
        let candidates = self.candidates();
        candidates
            .iter()
            .find(|build| build.version == self.version)
            .or_else(|| candidates.first())
            .copied()
    }

    pub(super) fn selected_version(&self) -> String {
        self.selected().map(|build| build.version.clone()).unwrap_or_default()
    }

    /// The version picker's rows.
    pub(super) fn choices(&self, filter: &str) -> Vec<(String, String)> {
        self.candidates()
            .into_iter()
            .filter(|build| build.version.to_lowercase().contains(filter))
            .map(|build| (build.version.clone(), build.note()))
            .collect()
    }

    /// Every build, whatever Minecraft version it plays — the version menu
    /// and the instance editor choose among all of them.
    pub(super) fn choices_all(&self, filter: &str) -> Vec<(String, String)> {
        self.builds
            .iter()
            .filter(|build| build.version.to_lowercase().contains(filter))
            .map(|build| (build.version.clone(), build.note()))
            .collect()
    }

    /// The chosen build as the control shows it beside the Minecraft
    /// version: its name and its size (or that it is installed).
    pub(super) fn build_label(&self) -> String {
        match self.selected() {
            Some(build) => format!("{} · {}", build.version, build.size_note()),
            None if self.is_loading => "Loading the Horizon versions…".into(),
            None => "No version found".into(),
        }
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
                "Each Horizon build plays one Minecraft version. The build and the game \
                 files are downloaded after you create the instance."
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

    /// The version control of a Horizon instance: one full-width pill,
    /// `( Minecraft <version> ▾ | <Horizon build> ▾ )` — the Minecraft
    /// version on the left narrows the builds, the build on the right is
    /// the one that plays it. With one Minecraft version the left half is
    /// a plain label.
    pub(super) fn render_rust_version_control(&self, cx: &mut Context<Self>) -> Div {
        let rust = &self.dialogs.rust;
        let minecraft = rust.minecraft_label();
        let versions = rust.minecraft_choices();
        let chosen = rust.minecraft.clone();
        let open = rust.minecraft_menu_open;
        let view = cx.entity().downgrade();

        let left: AnyElement = if versions.len() > 1 {
            let items: Vec<_> = versions
                .iter()
                .map(|version| {
                    let selected = chosen == *version;
                    let version = version.clone();
                    menu_item(
                        format!("Minecraft {version}"),
                        "check_circle",
                        selected,
                        &view,
                        move |this, _, cx| {
                            this.dialogs.rust.pick_minecraft(&version);
                            this.dialogs.version_choices_dirty = true;
                            cx.notify();
                        },
                    )
                })
                .collect();
            let trigger = material_button("java-minecraft-button", ButtonVariant::Text)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(6.0))
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(minecraft),
                        )
                        .child(button_icon("expand_more")),
                );
            MenuPopup::new(
                "java-minecraft-menu",
                trigger,
                MaterialMenu::new("java-minecraft-menu-items")
                    .width(232.0)
                    .items(items),
            )
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.dialogs.rust.minecraft_menu_open = *open;
                cx.notify();
            }))
            .into_any_element()
        } else {
            div()
                .pl(rem(16.0))
                .pr(rem(8.0))
                .child(
                    m3_type(div(), TypeRole::LabelLarge)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(minecraft),
                )
                .into_any_element()
        };

        let right = material_button("java-version-button", ButtonVariant::Text)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div().flex_1().min_w_0().overflow_hidden(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(self.dialogs.rust.build_label()),
                    )
                    .child(button_icon("expand_more")),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_version_picker(window, cx);
            }));

        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(28.0))
            .border_1()
            .border_color(color(ColorRole::OUTLINE))
            .pl(px(6.0))
            .pr(px(6.0))
            .child(left)
            .child(div().w(px(1.0)).h(px(24.0)).flex_shrink_0().bg(color(ColorRole::OUTLINE)))
            .child(right)
    }

    pub(super) fn render_rust_note(&self) -> Div {
        let (note, is_error) = self.dialogs.rust.note();
        div().children(dialogs::status_line(Some(note), is_error))
    }
}

#[cfg(test)]
mod tests {
    use super::{default_name, merge, minecraft_choices_of, minecraft_newer, RustCreate};

    fn builds() -> RustCreate {
        RustCreate {
            builds: merge(
                vec![
                    ("nightly-2026-12-26-b".into(), 5, Some("26.4.1".into())),
                    ("nightly-2026-12-25-a".into(), 5, Some("26.4.1".into())),
                    ("nightly-2026-12-10-c".into(), 7, Some("26.3".into())),
                ],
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
            [
                "nightly-2026-12-26-b",
                "nightly-2026-12-25-a",
                "nightly-2026-12-10-c",
                "nightly-2026-12-01-z"
            ]
        );
        assert_eq!(rows[1].1, "Installed · Minecraft 26.4.1");
        assert_eq!(rows[3].1, "Installed");
        assert_eq!(builds().choices("12-01").len(), 1);
    }

    /// A build that is not installed shows the Minecraft version it plays
    /// (known from the repository before the download) beside its size.
    #[test]
    fn every_build_shows_the_minecraft_version_it_plays() {
        let rows = builds().choices("");
        assert_eq!(rows[0].1, "Minecraft 26.4.1 · 5 B");
        assert_eq!(rows[2].1, "Minecraft 26.3 · 7 B");
        assert_eq!(
            builds().build_label(),
            "nightly-2026-12-26-b · 5 B",
            "the control shows the build without repeating the version"
        );
    }

    /// The Minecraft versions come newest first, by their numbers.
    #[test]
    fn the_minecraft_versions_come_newest_first() {
        assert_eq!(builds().minecraft_choices(), ["26.4.1", "26.3"]);
        assert_eq!(
            minecraft_choices_of(&builds().builds[..2]),
            ["26.4.1"],
            "one version is listed once"
        );
        use std::cmp::Ordering::*;
        assert_eq!(minecraft_newer("26.4.1", "26.3"), Greater);
        assert_eq!(minecraft_newer("26.4", "26.3.2"), Greater);
        assert_eq!(minecraft_newer("26.3", "26.4.1"), Less);
        assert_eq!(minecraft_newer("26.4.1", "26.4.1"), Equal);
        assert_eq!(minecraft_newer("27", "26.9"), Greater);
        assert_eq!(
            minecraft_newer("snapshot", "26.3"),
            Greater,
            "text sorts after numbers"
        );
    }

    /// Choosing a Minecraft version narrows the builds to those that play
    /// it and picks the newest of them; the instance editor still sees all.
    #[test]
    fn choosing_a_minecraft_version_narrows_the_builds() {
        let mut create = builds();
        assert_eq!(
            create.minecraft_label(),
            "Minecraft 26.4.1",
            "the chosen build's version"
        );

        create.pick_minecraft("26.3");
        assert_eq!(create.selected_version(), "nightly-2026-12-10-c");
        assert_eq!(create.minecraft_label(), "Minecraft 26.3");
        let rows = create.choices("");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "nightly-2026-12-10-c");
        assert_eq!(create.minecraft_of("nightly-2026-12-10-c"), "26.3");
        assert_eq!(
            create.choices_all("").len(),
            4,
            "the editor lists every build"
        );

        create.pick_minecraft("26.4.1");
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(create.choices("").len(), 2);
    }

    /// A Minecraft version no build plays leaves every build to choose from.
    #[test]
    fn a_version_no_build_plays_falls_back_to_every_build() {
        let mut create = builds();
        create.minecraft = "25.0".into();
        create.version = String::new();
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(create.choices("").len(), 4);
    }

    #[test]
    fn the_newest_is_chosen_until_the_player_picks_one() {
        let mut create = builds();
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(create.minecraft_of("nightly-2026-12-26-b"), "26.4.1");

        create.version = "nightly-2026-12-25-a".into();
        assert_eq!(create.creatable().unwrap().version, "nightly-2026-12-25-a");
        assert_eq!(create.minecraft_of("nightly-2026-12-01-z"), "Unknown");
    }

    #[test]
    fn sunrise_and_an_empty_list_create_nothing() {
        let mut create = builds();
        create.is_sunrise = true;
        assert!(create.creatable().unwrap_err().contains("0.1.3"));

        assert!(RustCreate::default().creatable().is_err());
        assert_eq!(
            RustCreate::default().minecraft_choices(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn an_unnamed_instance_is_called_after_its_date() {
        assert_eq!(
            default_name("nightly-2026-12-25-0342a42"),
            "Horizon 2026-12-25"
        );
        assert_eq!(default_name("custom"), "Horizon custom");
    }
}
