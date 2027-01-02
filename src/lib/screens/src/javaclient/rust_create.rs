//! What the create dialog asks for in Rust mode: the provider, the
//! Minecraft version and the Horizon build. Each Horizon build plays one
//! Minecraft version — read from the build's lock file, in the repository
//! before the build is installed — so the Minecraft version narrows the
//! builds, and the build is the one that gets downloaded. The builds come
//! from Horizon's two lines, the nightly one and the stable one, and the
//! channel chips choose which the choice is among.

use std::sync::atomic::AtomicBool;

use super::settings::human_bytes;
use super::*;
use crate::launcher::rust::instances as rust_instances;
use crate::launcher::rust::play::signed_in_account;
use crate::launcher::rust::release::{
    channel_of, installed_engines, list_engine_releases, minecraft_versions, ReleaseChannel,
};

const SUNRISE_LATER: &str = "Sunrise is coming in 0.1.3.";
/// The Minecraft version of a build that was never installed.
const UNKNOWN_GAME: &str = "Unknown";

/// The word a channel goes by in the version control.
fn channel_label(channel: ReleaseChannel) -> &'static str {
    match channel {
        ReleaseChannel::Nightly => "Nightly",
        ReleaseChannel::Stable => "Stable",
    }
}

/// One Horizon build to choose.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Build {
    /// Which of Horizon's lines the build is from.
    pub channel: ReleaseChannel,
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
        let line = channel_label(self.channel);
        match (&self.minecraft, self.is_installed) {
            (Some(minecraft), true) => format!("{line} · Installed · Minecraft {minecraft}"),
            (Some(minecraft), false) => {
                format!("{line} · Minecraft {minecraft} · {}", human_bytes(self.size))
            }
            (None, true) => format!("{line} · Installed"),
            (None, false) => format!("{line} · {}", human_bytes(self.size)),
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
pub(super) fn minecraft_choices_of(builds: &[&Build]) -> Vec<String> {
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
fn merge(listed: Vec<Build>, installed: Vec<Build>) -> Vec<Build> {
    let mut builds = listed;
    for installed in installed {
        match builds.iter_mut().find(|build| build.version == installed.version) {
            Some(build) => {
                build.is_installed = true;
                build.minecraft = installed.minecraft;
            }
            None => builds.push(installed),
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
    let installed = installed_engines()
        .unwrap_or_default()
        .into_iter()
        .map(|engine| {
            let minecraft = engine.minecraft_version().ok();
            Build {
                channel: channel_of(&engine.version),
                version: engine.version,
                size: 0,
                is_installed: true,
                minecraft,
            }
        })
        .collect();
    let cancel = AtomicBool::new(false);
    let (listed, error) = match list_engine_releases(&cancel) {
        Ok(releases) => {
            // Each build's Minecraft version, from the repository's lock
            // file at the build's commit — or, for a stable, its tag, which
            // names the same place (remembered on disk after the first
            // read).
            let versions = minecraft_versions(&releases, &cancel);
            let listed = releases
                .into_iter()
                .zip(versions)
                .map(|(release, minecraft)| Build {
                    channel: release.channel,
                    version: release.version,
                    size: release.size,
                    is_installed: false,
                    minecraft,
                })
                .collect();
            (listed, None)
        }
        Err(e) => (Vec::new(), Some(format!("Could not list the Horizon versions: {e:#}"))),
    };
    Found {
        builds: merge(listed, installed),
        error,
        account_error: signed_in_account().err().map(|e| e.to_string()),
    }
}

/// The Rust side of the create dialog, also used to change an instance's build.
///
/// The choice is two steps (`VersionStep`): the Minecraft version is picked
/// first, and only then does the Horizon build that plays it appear.
#[derive(Default)]
pub(super) struct RustCreate {
    is_sunrise: bool,
    /// Which of Horizon's lines the choice is among — a per-dialog choice,
    /// like the Java dialog's version-type flags. The nightly line holds
    /// the nightly builds (the rolling build among them); the stable one
    /// the numbered releases.
    pub channel: ReleaseChannel,
    /// The Minecraft version the build must play; empty: not chosen yet
    /// (a new instance) or no build says which it plays.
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

/// Where the version control is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VersionStep {
    /// The Minecraft version is not chosen and the builds say which they
    /// play: only the Minecraft half shows.
    Minecraft,
    /// The build is chosen among those that play the chosen Minecraft
    /// version (or among all of them when none says which it plays).
    Build,
}

impl RustCreate {
    /// A new instance starts over: the Minecraft version is chosen first.
    pub(super) fn reset_choice(&mut self) {
        self.minecraft.clear();
        self.version.clear();
        self.minecraft_menu_open = false;
        self.error = None;
    }

    /// The step the version control is on.
    pub(super) fn step(&self) -> VersionStep {
        if self.minecraft.is_empty() && !self.minecraft_choices().is_empty() {
            VersionStep::Minecraft
        } else {
            VersionStep::Build
        }
    }

    /// Switch the channel the choice is among: the other line's builds are
    /// another set, so the choice starts over — the Minecraft version
    /// first, as a new instance's does.
    pub(super) fn pick_channel(&mut self, channel: ReleaseChannel) {
        self.channel = channel;
        self.minecraft.clear();
        self.version.clear();
        self.minecraft_menu_open = false;
    }

    /// The builds the choice is among: those of the chosen channel that
    /// play the chosen Minecraft version (all of the channel when none is
    /// chosen, or when none of it plays it).
    fn candidates(&self) -> Vec<&Build> {
        let matching: Vec<&Build> = self
            .builds
            .iter()
            .filter(|build| build.channel == self.channel)
            .filter(|build| self.minecraft.is_empty() || build.minecraft.as_deref() == Some(self.minecraft.as_str()))
            .collect();
        if matching.is_empty() {
            self.builds.iter().filter(|build| build.channel == self.channel).collect()
        } else {
            matching
        }
    }

    /// The Minecraft versions to choose from, newest first.
    pub(super) fn minecraft_choices(&self) -> Vec<String> {
        let of_channel: Vec<&Build> = self
            .builds
            .iter()
            .filter(|build| build.channel == self.channel)
            .collect();
        minecraft_choices_of(&of_channel)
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
        if !self.minecraft.is_empty() {
            return format!("Minecraft {}", self.minecraft);
        }
        if self.step() == VersionStep::Minecraft {
            return "Choose the Minecraft version".into();
        }
        // No build says which Minecraft version it plays.
        if self.is_loading && self.builds.is_empty() {
            return "Loading the Minecraft versions…".into();
        }
        match self.selected().and_then(|build| build.minecraft.as_deref()) {
            Some(version) => format!("Minecraft {version}"),
            None => "Minecraft version".into(),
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

    /// Every build of the chosen channel, whatever Minecraft version it
    /// plays — the instance editor chooses among all of them (the build
    /// an instance is on is added to the row whatever its channel).
    pub(super) fn choices_all(&self, filter: &str) -> Vec<(String, String)> {
        self.builds
            .iter()
            .filter(|build| build.channel == self.channel)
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
        if self.step() == VersionStep::Minecraft {
            return (
                "Each Horizon build plays one Minecraft version. Choose the Minecraft version \
                 you want to play, and the Horizon builds that play it follow."
                    .into(),
                false,
            );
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
        if self.step() == VersionStep::Minecraft {
            return Err(
                "Choose the Minecraft version first, then the Horizon build that plays it."
                    .into(),
            );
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

    /// The Nightly / Stable chips that narrow the builds to one of Horizon's
    /// lines. The create dialog's version control and the instance editor's
    /// version row share them; the choice stays for the dialog's life, like
    /// the Java dialog's version-type flags.
    pub(super) fn render_rust_channel_chips(&self, cx: &mut Context<Self>) -> Div {
        let chips = [ReleaseChannel::Nightly, ReleaseChannel::Stable].map(|channel| {
            let view = cx.entity().downgrade();
            let label = channel_label(channel);
            FilterChip::new(format!("java-rust-channel-{}", label.to_lowercase()), label)
                .selected(self.dialogs.rust.channel == channel)
                .on_toggle(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.dialogs.rust.pick_channel(channel);
                        this.dialogs.version_choices_dirty = true;
                        cx.notify();
                    });
                })
        });
        div().flex().flex_row().flex_wrap().gap(rem(8.0)).children(chips)
    }

    pub(super) fn rust_version_label(&self) -> String {
        self.dialogs.rust.button_label()
    }

    /// The version control of a Horizon instance: two fields, one under
    /// the other, in the shape of the Java dialog's — "Game version" over
    /// "Engine version".
    ///
    /// The game version is chosen first. Until one is, the engine field
    /// waits beside it: dimmed, and saying that it wants a game version.
    /// The moment one is chosen the engine field wakes, and its choice
    /// (the newest Horizon build that plays that game version) rises into
    /// place on the fast spatial spring — once for every newly chosen
    /// game version, so the engine visibly follows the game.
    pub(super) fn render_rust_version_control(&mut self, cx: &mut Context<Self>) -> Div {
        let rust = &self.dialogs.rust;
        let minecraft = rust.minecraft_label();
        let versions = rust.minecraft_choices();
        let chosen = rust.minecraft.clone();
        let view = cx.entity().downgrade();
        let waiting = rust.step() == VersionStep::Minecraft;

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
        // The game field is the live one while no game version is chosen:
        // its label takes the primary colour to say so.
        let minecraft_ink = if waiting {
            ColorRole::PRIMARY
        } else {
            ColorRole::ON_SURFACE
        };
        let outlined = |id: &'static str| {
            material_button(id, ButtonVariant::Outlined)
                .w_full()
                .button_size(ButtonSize::Medium)
        };
        let game_trigger = outlined("java-minecraft-button").child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(12.0))
                .child(
                    m3_type(div().flex_1().min_w_0().truncate(), TypeRole::BodyLarge)
                        .text_color(color(minecraft_ink))
                        .child(minecraft.clone()),
                )
                .child(button_icon("expand_more")),
        );
        let game_field: AnyElement = if versions.is_empty() {
            // Nothing to list yet: the field says what it is waiting for.
            outlined("java-minecraft-button")
                .disabled(true)
                .child(
                    m3_type(div().w_full(), TypeRole::BodyLarge)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(minecraft),
                )
                .into_any_element()
        } else {
            self.suck_dropdown(
                "java-minecraft",
                suck_menu::SuckOrigin::field(),
                game_trigger,
                MaterialMenu::new("java-minecraft-menu-items")
                    .width(232.0)
                    .items(items),
                cx,
            )
        };

        // The engine's choice rises in each time a game version is chosen
        // (the element's id carries the game version, so a new one replays
        // the entrance).
        let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
        let rise = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
        let build_label = self.dialogs.rust.build_label();
        let engine_ink = if waiting {
            ColorRole::ON_SURFACE_VARIANT
        } else {
            ColorRole::ON_SURFACE
        };
        let engine_text = if waiting {
            "Choose a game version first".to_string()
        } else {
            build_label
        };
        let engine_field = outlined("java-version-button")
            .disabled(waiting)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().child(
                            div()
                                .id(SharedString::from(format!(
                                    "java-rust-build-choice-{}-{}",
                                    chosen,
                                    !waiting
                                )))
                                .with_animation("java-rust-build-choice", rise, |el, delta| {
                                    let d = delta.clamp(0.0, 1.0);
                                    el.opacity(d).mt(px(10.0 * (1.0 - d)))
                                })
                                .child(
                                    m3_type(div().min_w_0().truncate(), TypeRole::BodyLarge)
                                        .text_color(color(engine_ink))
                                        .child(engine_text),
                                ),
                        ),
                    )
                    .child(button_icon("expand_more")),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if this.dialogs.rust.step() == VersionStep::Build {
                    this.toggle_version_picker(window, cx);
                }
            }));

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(super::dialogs::field_label("Game version"))
            .child(game_field)
            .child(super::dialogs::field_label("Engine version"))
            .child(engine_field)
            .child(super::dialogs::field_label("Channel"))
            .child(self.render_rust_channel_chips(cx))
    }

    pub(super) fn render_rust_note(&self) -> Div {
        let (note, is_error) = self.dialogs.rust.note();
        div().children(dialogs::status_line(Some(note), is_error))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        channel_label, channel_of, default_name, merge, minecraft_choices_of, minecraft_newer,
        Build, ReleaseChannel, RustCreate, VersionStep,
    };

    fn build(version: &str, size: u64, minecraft: Option<&str>) -> Build {
        Build {
            channel: channel_of(version),
            version: version.into(),
            size,
            is_installed: false,
            minecraft: minecraft.map(str::to_string),
        }
    }

    fn installed(version: &str, minecraft: Option<&str>) -> Build {
        let mut build = build(version, 0, minecraft);
        build.is_installed = true;
        build
    }

    fn builds() -> RustCreate {
        RustCreate {
            builds: merge(
                vec![
                    build("nightly-2026-12-26-b", 5, Some("26.4.1")),
                    build("nightly-2026-12-25-a", 5, Some("26.4.1")),
                    build("v0.2.97", 7, Some("26.3")),
                ],
                vec![
                    installed("nightly-2026-12-25-a", Some("26.4.1")),
                    installed("nightly-2026-12-01-z", None),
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
                "nightly-2026-12-01-z"
            ],
            "the stable build waits for its own chip"
        );
        assert_eq!(rows[1].1, "Nightly · Installed · Minecraft 26.4.1");
        assert_eq!(rows[2].1, "Nightly · Installed");
        assert_eq!(builds().choices("12-01").len(), 1);
    }

    /// A build that is not installed shows the Minecraft version it plays
    /// (known from the repository before the download) beside its size.
    #[test]
    fn every_build_shows_the_minecraft_version_it_plays() {
        let rows = builds().choices("");
        assert_eq!(rows[0].1, "Nightly · Minecraft 26.4.1 · 5 B");
        assert_eq!(
            builds().build_label(),
            "nightly-2026-12-26-b · 5 B",
            "the control shows the build without repeating the version"
        );
    }

    /// The channel chips narrow the choice to one of Horizon's lines: the
    /// nightly one keeps the nightly builds (the rolling build among
    /// them), the stable one lists the numbered releases — every row
    /// naming its line. Switching starts the choice over: the other line
    /// plays other versions.
    #[test]
    fn the_channel_narrows_the_builds_to_one_line() {
        let mut create = builds();
        assert_eq!(create.channel, ReleaseChannel::Nightly, "the nightly line comes first");
        assert_eq!(create.minecraft_choices(), ["26.4.1"]);

        create.pick_channel(ReleaseChannel::Stable);
        assert_eq!(create.step(), VersionStep::Minecraft, "the choice starts over");
        assert_eq!(create.minecraft_choices(), ["26.3"]);
        let rows = create.choices("");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "v0.2.97");
        assert_eq!(rows[0].1, "Stable · Minecraft 26.3 · 7 B");
        assert_eq!(create.minecraft_of("v0.2.97"), "26.3");

        create.pick_minecraft("26.3");
        assert_eq!(create.selected_version(), "v0.2.97");

        create.pick_channel(ReleaseChannel::Nightly);
        assert!(create.minecraft.is_empty(), "nothing carries over from the other line");
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(channel_label(ReleaseChannel::Stable), "Stable");
    }

    /// The Minecraft versions come newest first, by their numbers.
    #[test]
    fn the_minecraft_versions_come_newest_first() {
        assert_eq!(builds().minecraft_choices(), ["26.4.1"]);
        let two: Vec<&Build> = builds().builds.iter().take(2).collect();
        assert_eq!(
            minecraft_choices_of(&two),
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

    /// A new instance chooses the Minecraft version first: until then the
    /// control is on its first step, names no build and creates nothing.
    #[test]
    fn the_minecraft_version_is_chosen_before_any_build() {
        let mut create = builds();
        assert_eq!(create.step(), VersionStep::Minecraft);
        assert_eq!(create.minecraft_label(), "Choose the Minecraft version");
        assert_eq!(create.version, "", "no build is chosen yet");
        let reason = create.creatable().unwrap_err();
        assert!(reason.contains("Minecraft version first"), "{reason}");
        assert_eq!(
            create.note(),
            (
                "Each Horizon build plays one Minecraft version. Choose the Minecraft \
                 version you want to play, and the Horizon builds that play it follow."
                    .to_string(),
                false
            )
        );

        // Choosing moves to the build, the newest that plays the version.
        create.pick_minecraft("26.4.1");
        assert_eq!(create.step(), VersionStep::Build);
        assert_eq!(create.minecraft_label(), "Minecraft 26.4.1");
        assert_eq!(create.creatable().unwrap().version, "nightly-2026-12-26-b");
    }

    /// A build list that says no Minecraft version cannot ask for one: the
    /// builds are chosen directly.
    #[test]
    fn builds_that_say_no_minecraft_version_skip_the_choice() {
        let mut create = builds();
        for build in &mut create.builds {
            build.minecraft = None;
        }
        assert_eq!(create.step(), VersionStep::Build);
        assert_eq!(create.minecraft_label(), "Minecraft version");
        assert_eq!(create.creatable().unwrap().version, "nightly-2026-12-26-b");
    }

    /// Opening the create dialog again starts over at the Minecraft version.
    #[test]
    fn reset_choice_returns_to_the_first_step() {
        let mut create = builds();
        create.pick_minecraft("26.4.1");
        create.error = Some("old list error".into());

        create.reset_choice();

        assert_eq!(create.step(), VersionStep::Minecraft);
        assert!(create.minecraft.is_empty() && create.version.is_empty());
        assert!(!create.minecraft_menu_open && create.error.is_none());
    }

    /// Choosing a Minecraft version narrows the builds to those that play
    /// it and picks the newest of them; the instance editor still sees all
    /// of the channel.
    #[test]
    fn choosing_a_minecraft_version_narrows_the_builds() {
        let mut create = builds();
        assert_eq!(create.step(), VersionStep::Minecraft);

        create.pick_minecraft("26.4.1");
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(create.minecraft_label(), "Minecraft 26.4.1");
        let rows = create.choices("");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, "nightly-2026-12-26-b");
        assert_eq!(create.minecraft_of("nightly-2026-12-26-b"), "26.4.1");
        assert_eq!(
            create.choices_all("").len(),
            3,
            "the editor lists every build of the channel"
        );

        create.version = "nightly-2026-12-25-a".into();
        assert_eq!(create.choices("").len(), 2);
    }

    /// A Minecraft version no build plays leaves every build of the
    /// channel to choose from.
    #[test]
    fn a_version_no_build_plays_falls_back_to_every_build_of_the_channel() {
        let mut create = builds();
        create.minecraft = "25.0".into();
        create.version = String::new();
        assert_eq!(create.selected_version(), "nightly-2026-12-26-b");
        assert_eq!(create.choices("").len(), 3);
    }

    #[test]
    fn the_newest_is_chosen_until_the_player_picks_one() {
        let mut create = builds();
        create.pick_minecraft("26.4.1");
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
        assert_eq!(default_name("v0.2.97"), "Horizon v0.2.97");
    }
}
