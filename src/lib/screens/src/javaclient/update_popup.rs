//! The update popup — the launcher's whole update menu, as one popup.
//!
//! Three pages, each entering on the expressive shared-axis motion:
//!
//! 1. **Checking** — "Checking Releases of Release" (or Beta): the
//!    channel's release page is read under the Material 2 running line.
//! 2. **List** — every release the channel publishes, newest first, as a
//!    card on a timeline: its version, its track in parentheses, its
//!    date, and whether it is the installed build, an update, or the
//!    latest. The navbar reads Back · Refresh · Update ▾ — "Update"
//!    always installs the newest release; the dropdown beside it offers
//!    "Update to latest" and "Update to selected version" (a card is
//!    selected by clicking it).
//! 3. **Downloading** — the update is handed to the updater.
//!
//! The state lives on [`UpdatePopup`] (pure logic, testable without a
//! window); the rendering on `JavaClientView`, like every other screen.

use super::preparing::m3_linear_indicator;
use super::*;

/// The popup's width — wide enough for a version card to breathe.
pub(super) const POPUP_WIDTH: f32 = 780.0;

/// Which page the popup shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    /// Reading the channel's release page.
    Checking,
    /// Every release, as cards.
    List,
    /// Handing the update to the updater.
    Downloading,
}

impl Page {
    pub(super) fn index(self) -> usize {
        match self {
            Self::Checking => 0,
            Self::List => 1,
            Self::Downloading => 2,
        }
    }
}

/// The popup's state.
#[derive(Debug)]
pub(super) struct UpdatePopup {
    pub open: bool,
    pub page: Page,
    /// The channel being read — the launcher's effective channel when
    /// the popup opened.
    pub channel: crate::launcher::update::UpdateChannel,
    /// Every release the channel publishes, in the page's order.
    pub releases: Vec<crate::launcher::update::UpdateRelease>,
    /// The selected card's verid — the target of "Update to selected
    /// version".
    pub selected: Option<u64>,
    /// Why the last check failed, if it did.
    pub error: Option<String>,
    /// The update being installed, when one is.
    pub target: Option<crate::launcher::update::UpdateRelease>,
    /// When the current page appeared — the entrance animations count
    /// from here.
    pub entered_ms: f64,
    /// Bumped on every page change so the one-shot entrances replay.
    pub generation: u64,
    /// The Update ▾ dropdown, open.
    pub menu_open: bool,
}

impl Default for UpdatePopup {
    fn default() -> Self {
        Self {
            open: false,
            page: Page::Checking,
            channel: crate::launcher::update::UpdateChannel::Release,
            releases: Vec::new(),
            selected: None,
            error: None,
            target: None,
            entered_ms: 0.0,
            generation: 0,
            menu_open: false,
        }
    }
}

impl UpdatePopup {
    /// The newest release the channel publishes (the highest verid).
    pub fn latest(&self) -> Option<&crate::launcher::update::UpdateRelease> {
        self.releases.iter().max_by_key(|r| r.verid)
    }

    /// The selected card's release.
    pub fn selected_release(&self) -> Option<&crate::launcher::update::UpdateRelease> {
        let selected = self.selected?;
        self.releases.iter().find(|r| r.verid == selected)
    }

    /// Whether `release` is the build running right now — same track
    /// number on the same channel. A Release build's number means
    /// nothing on the Beta line and vice versa.
    pub fn is_installed(&self, release: &crate::launcher::update::UpdateRelease) -> bool {
        self.channel.is_beta() == crate::version::is_beta()
            && release.verid == crate::version::verid()
    }

    /// Whether `release` is newer than the running build — only on the
    /// build's own channel (a channel switch is never an "update").
    pub fn is_update(&self, release: &crate::launcher::update::UpdateRelease) -> bool {
        self.channel.is_beta() == crate::version::is_beta()
            && release.verid > crate::version::verid()
    }

    /// Page 1's headline: "Checking Releases of Release" / "… of Beta".
    pub fn checking_headline(&self) -> String {
        format!("Checking Releases of {}", self.channel.label())
    }

    /// Move to `page` and restart its entrance animations.
    pub fn enter(&mut self, page: Page, now_ms: f64) {
        if self.page != page {
            self.generation += 1;
        }
        self.page = page;
        self.entered_ms = now_ms;
        self.menu_open = false;
    }

    /// The releases newest first — the list's order.
    pub fn releases_newest_first(&self) -> Vec<&crate::launcher::update::UpdateRelease> {
        let mut releases: Vec<_> = self.releases.iter().collect();
        releases.sort_by(|a, b| b.verid.cmp(&a.verid));
        releases
    }
}

/// A card's status line: what this release is to the running build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CardStatus {
    /// The build running right now.
    Installed,
    /// Newer than the running build.
    Update,
    /// Older than the running build.
    Older,
    /// On another channel — no comparison.
    OtherChannel,
}

impl UpdatePopup {
    pub fn status(&self, release: &crate::launcher::update::UpdateRelease) -> CardStatus {
        if self.is_installed(release) {
            CardStatus::Installed
        } else if self.channel.is_beta() != crate::version::is_beta() {
            CardStatus::OtherChannel
        } else if self.is_update(release) {
            CardStatus::Update
        } else {
            CardStatus::Older
        }
    }
}

// ─── Actions ───────────────────────────────────────────────────────────────

impl JavaClientView {
    /// Open the popup on its first page and read the channel's releases.
    pub(super) fn open_update_popup(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.update_popup.channel = self.update_channel();
        self.update_popup.releases.clear();
        self.update_popup.selected = None;
        self.update_popup.error = None;
        self.update_popup.target = None;
        self.update_popup.open = true;
        self.update_popup.enter(Page::Checking, now);
        self.update_popup_check(cx);
    }

    pub(super) fn close_update_popup(&mut self, cx: &mut Context<Self>) {
        self.update_popup.open = false;
        self.update_popup.menu_open = false;
        cx.notify();
    }

    /// Read the channel's release page; the list follows when it lands.
    pub(super) fn update_popup_check(&mut self, cx: &mut Context<Self>) {
        self.update_popup.enter(Page::Checking, self.now_ms());
        self.update_popup.error = None;
        cx.notify();
        let channel = self.update_popup.channel;
        cx.spawn(async move |this, cx| {
            // reqwest futures need a live Tokio reactor at poll time; GPUI's
            // executors are smol-based, so the blocking twin runs on the
            // background executor (the Settings check's own pattern).
            let index = cx
                .background_executor()
                .spawn(async move { crate::launcher::update::fetch_index_blocking(channel) })
                .await;
            this.update(cx, |this, cx| {
                let now = this.now_ms();
                match index {
                    Ok(index) => {
                        this.update_popup.releases = index.releases;
                        this.update_popup.selected = None;
                        this.update_popup.error = None;
                        this.update_popup.enter(Page::List, now);
                        // Remember the check for the Settings page's facts.
                        let latest = this
                            .update_popup
                            .latest()
                            .map(|r| (r.verid, r.version.clone(), r.date_added.clone()));
                        if let Some((verid, version, date)) = latest {
                            this.settings.update.latest = Some(version.clone());
                            this.settings.update.latest_verid = Some(verid);
                            this.settings.update.release_date = date.clone();
                            this.settings.update.releases = this.update_popup.releases.clone();
                            this.settings.data.updater.last_check =
                                Some(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string());
                            this.settings.data.updater.known_latest = Some(version);
                            this.settings.data.updater.known_latest_verid = Some(verid);
                            this.settings.data.updater.known_release_date = date;
                            let _ = crate::launcher::data::save_settings(&this.settings.data);
                        }
                    }
                    Err(error) => {
                        this.update_popup.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Select a card — the target of "Update to selected version".
    pub(super) fn update_popup_pick(&mut self, verid: u64, cx: &mut Context<Self>) {
        self.update_popup.selected = (self.update_popup.selected != Some(verid)).then_some(verid);
        cx.notify();
    }

    pub(super) fn update_popup_toggle_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.update_popup.menu_open = open;
        cx.notify();
    }

    /// Install a release: the newest (`None`) or a selected one. The
    /// popup moves to its download page and the updater takes over.
    pub(super) fn update_popup_install(&mut self, verid: Option<u64>, cx: &mut Context<Self>) {
        // "Update to selected version" names the selected card; a verid
        // that is not the selection (a stale menu click) falls back to
        // the card with that number.
        let target = match verid {
            Some(verid) => self
                .update_popup
                .selected_release()
                .filter(|r| r.verid == verid)
                .or_else(|| self.update_popup.releases.iter().find(|r| r.verid == verid))
                .cloned(),
            None => self.update_popup.latest().cloned(),
        };
        let Some(target) = target else {
            return;
        };
        self.update_popup.target = Some(target.clone());
        self.update_popup.enter(Page::Downloading, self.now_ms());
        self.update_popup.menu_open = false;
        cx.notify();

        let install_dir = match crate::launcher::update::install_dir() {
            Ok(dir) => dir,
            Err(error) => {
                self.update_popup.error = Some(format!(
                    "Could not resolve the FolaMC install folder: {error:#}"
                ));
                return;
            }
        };
        let info = crate::launcher::update::UpdateInfo {
            payload_path: None,
            curr_version_id: crate::version::verid(),
            curr_version: crate::version::version(),
            installed_date: self
                .settings
                .data
                .updater
                .installed_date
                .clone()
                .unwrap_or_default(),
            update_version_id: target.verid,
            update_version: target.version.clone(),
            channel: self.update_popup.channel,
        };
        if let Err(error) = self.hand_off_to_updater(&install_dir, &info, cx) {
            self.update_popup.error = Some(error);
            self.update_popup.enter(Page::List, self.now_ms());
            cx.notify();
        }
    }

    /// Write `update.info` beside the updater and start it; the launcher
    /// then quits so its files can be replaced. Shared by the popup and
    /// the Settings page's channel switches.
    pub(super) fn hand_off_to_updater(
        &mut self,
        install_dir: &std::path::Path,
        info: &crate::launcher::update::UpdateInfo,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        crate::launcher::update::write_update_info(install_dir, info)
            .map_err(|e| format!("Could not write update.info: {e:#}"))?;

        // The bundled updater's name: an AppImage install ships
        // `updater.appimage` beside `folamc.appimage`; a plain binary
        // install (the platform zip, a dev build) ships `updater`.
        let updater = if cfg!(target_os = "windows") {
            install_dir.join("updater.exe")
        } else if std::env::var("APPIMAGE").is_ok() {
            install_dir.join("updater.appimage")
        } else {
            install_dir.join("updater")
        };
        match std::process::Command::new(&updater)
            .current_dir(install_dir)
            .spawn()
        {
            Ok(_child) => {
                tracing::info!(
                    "updater started ({}) — quitting so it can replace this install",
                    updater.display()
                );
                // The updater's dialog takes over; this process must exit
                // so its binaries can be replaced.
                cx.quit();
                Ok(())
            }
            Err(e) => Err(format!(
                "Could not start the updater at {}: {e} — install the update from the {} release page ({}).",
                updater.display(),
                info.channel.repo_name(),
                info.channel.releases_page_url()
            )),
        }
    }
}

// ─── Rendering ─────────────────────────────────────────────────────────────

/// The page entrance: slides in from the right and fades up on the fast
/// expressive spring, the overshoot giving it a small recoil.
fn page_enter(page: Page, generation: u64, el: Div) -> AnyElement {
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
    let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
        .with_easing(folamc_ui_kit::xml::motion::easing(token));
    el.id(SharedString::from(format!(
        "java-update-page-{}-{generation}",
        page.index()
    )))
    .with_animation("java-update-page-enter", anim, |el, delta| {
        el.opacity(delta.clamp(0.0, 1.0))
            .ml(px(28.0 * (1.0 - delta)))
    })
    .into_any_element()
}

/// A card's entrance: a beat behind the page, then it rises in on the
/// bouncy spring. `step` staggers the cards (40 ms each, capped).
fn card_enter(verid: u64, generation: u64, step: usize, el: Stateful<Div>) -> AnyElement {
    const STEP_MS: u64 = 40;
    const MAX_STEPS: u64 = 6;
    let delay = (step as u64).min(MAX_STEPS) * STEP_MS;
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
    let anim =
        gpui_kit::Animation::new(std::time::Duration::from_millis(delay + token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
    let gate = (delay as f32 / (delay + token.duration_ms) as f32).clamp(0.0, 0.9);
    el.id(SharedString::from(format!(
        "java-update-card-{verid}-{generation}"
    )))
    .with_animation("java-update-card-enter", anim, move |el, delta| {
        let grown = if gate > 0.0 {
            (delta - gate) / (1.0 - gate)
        } else {
            delta
        };
        el.opacity(grown.clamp(0.0, 1.0))
            .mt(px(16.0 * (1.0 - grown.max(0.0))))
    })
    .into_any_element()
}

impl JavaClientView {
    pub(super) fn render_update_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let now = self.now_ms();
        // The facts the navbar needs, copied out before the page renderers
        // take `&mut self`.
        let (page, generation, selected, menu_open, has_releases) = {
            let popup = &self.update_popup;
            (
                popup.page,
                popup.generation,
                popup.selected,
                popup.menu_open,
                !popup.releases.is_empty(),
            )
        };
        let headline: SharedString = match page {
            Page::Checking => self.update_popup.checking_headline().into(),
            Page::List => format!("Updates — {}", self.update_popup.channel.label()).into(),
            Page::Downloading => "Installing the update".into(),
        };

        // The page body.
        let body: AnyElement = match page {
            Page::Checking => self.render_update_popup_checking(now, cx),
            Page::List => self.render_update_popup_list(window, generation, now, cx),
            Page::Downloading => self.render_update_popup_downloading(generation, cx),
        };

        // The navbar: Back · Refresh · … · Update ▾.
        let mut back = material_button("java-update-back", ButtonVariant::Text)
            .icon(button_icon("arrow_back"))
            .child("Back");
        back = back.on_click(cx.listener(|this, _, _, cx| this.close_update_popup(cx)));
        let mut refresh = material_button("java-update-refresh", ButtonVariant::Text)
            .icon(button_icon("refresh"))
            .child("Refresh");
        refresh = refresh.on_click(cx.listener(|this, _, _, cx| this.update_popup_check(cx)));

        // "Update" always installs the newest release the list shows.
        let mut update = material_button("java-update-install-latest", ButtonVariant::Filled)
            .icon(button_icon("system_update_alt"))
            .child("Update")
            .disabled(!has_releases);
        update = update.on_click(cx.listener(|this, _, _, cx| this.update_popup_install(None, cx)));
        // The dropdown beside "Update": the controlled MenuPopup the
        // Settings menus use, anchored to a caret button.
        let latest_selected = selected.is_none();
        let items = vec![
            menu_item(
                "Update to latest",
                "download",
                latest_selected,
                &view,
                |this, _, cx| this.update_popup_install(None, cx),
            ),
            menu_item(
                "Update to selected version",
                "check_circle",
                !latest_selected,
                &view,
                |this, _, cx| this.update_popup_install(this.update_popup.selected, cx),
            ),
        ];
        let caret = material_button("java-update-menu-caret", ButtonVariant::Tonal)
            .icon(button_icon("expand_more"))
            .disabled(!has_releases);
        let dropdown = MenuPopup::new(
            "java-update-popup-menu",
            caret,
            MaterialMenu::new("java-update-popup-menu-items").items(items),
        )
        .open(menu_open)
        .on_open_change(cx.listener(|this, open: &bool, _, cx| {
            this.update_popup_toggle_menu(*open, cx);
        }));

        let navbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(back)
            .child(refresh)
            .child(div().flex_1())
            .child(update)
            .child(dropdown);

        MaterialDialog::new("java-update-popup")
            .size(DialogSize::Large)
            .width(POPUP_WIDTH)
            .headline(headline)
            .close_button("Close")
            .animation(DialogAnimation::SlideUp)
            .modal(self.update_popup.open)
            .content(dialog_content(body))
            .action(navbar)
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_update_popup(cx));
                }
            })
    }

    /// Page 1: the running line under "Checking Releases of …".
    fn render_update_popup_checking(&mut self, now: f64, cx: &mut Context<Self>) -> AnyElement {
        let channel = self.update_popup.channel;
        let error = self.update_popup.error.clone();
        let _ = cx;
        page_enter(
            Page::Checking,
            self.update_popup.generation,
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(28.0))
                .child(role_icon("cloud_sync", 36.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(format!("Checking Releases of {}", channel.label())),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("Reading github.com/{} …", channel.repo())),
                )
                .child(div().w(px(320.0)).child(m3_linear_indicator(0.0, now)))
                .when_some(error, |el, error| {
                    el.child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ERROR))
                            .child(format!("Check failed: {error}")),
                    )
                }),
        )
    }

    /// Page 2: every release as a card, newest first.
    fn render_update_popup_list(
        &mut self,
        window: &mut Window,
        generation: u64,
        _now: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let releases = self.update_popup.releases_newest_first();
        let latest_verid = self.update_popup.latest().map(|r| r.verid);
        let selected = self.update_popup.selected;
        let room = (f32::from(window.viewport_size().height) - 300.0).max(240.0);
        let mut list = div().flex().flex_col().gap(px(10.0)).w_full().pb(px(4.0));
        for (step, release) in releases.into_iter().enumerate() {
            let verid = release.verid;
            let status = self.update_popup.status(release);
            let is_latest = Some(verid) == latest_verid;
            let is_selected = selected == Some(verid);
            let view = cx.entity().downgrade();
            let date = release.date_added.clone().unwrap_or_else(|| "—".into());
            let card = div()
                .id(SharedString::from(format!("java-update-card-body-{verid}")))
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.update_popup_pick(verid, cx));
                })
                .w_full()
                .rounded(px(16.0))
                .px(px(16.0))
                .py(px(12.0))
                .bg(color(if is_selected {
                    ColorRole::SECONDARY_CONTAINER
                } else {
                    ColorRole::SURFACE_CONTAINER_HIGHEST
                }))
                .when(is_selected, |el| {
                    el.border_1().border_color(color(ColorRole::PRIMARY))
                })
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(release.version.clone()),
                        )
                        .child(
                            m3_type(div(), TypeRole::LabelMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("({})", release.verid)),
                        )
                        .child(div().flex_1())
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("Published {date}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .when(is_latest, |el| {
                            el.child(status_chip_text("Latest", ColorRole::PRIMARY))
                        })
                        .when(status == CardStatus::Installed, |el| {
                            el.child(status_chip_text("Installed", ColorRole::SECONDARY))
                        })
                        .when(status == CardStatus::Update, |el| {
                            el.child(status_chip_text("Update available", ColorRole::TERTIARY))
                        })
                        .when(status == CardStatus::Older, |el| {
                            el.child(status_chip_text(
                                "Older than this build",
                                ColorRole::OUTLINE,
                            ))
                        }),
                );
            list = list.child(card_enter(verid, generation, step, card));
        }
        let content = div().flex().flex_col().gap(px(10.0)).w_full()
            .child(m3_type(div(), TypeRole::BodySmall).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(format!(
                "Every release on the {} channel. Click a card to select it; Update always installs the latest.",
                self.update_popup.channel.label()
            )))
            .child(list);
        let scroll = div()
            .id("java-update-popup-scroll")
            .w_full()
            .max_h(px(room))
            .overflow_y_scroll()
            .child(dialog_content(content));
        page_enter(Page::List, generation, div().w_full().child(scroll))
    }

    /// Page 3: the updater takes over.
    fn render_update_popup_downloading(
        &mut self,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = self.update_popup.target.clone();
        let error = self.update_popup.error.clone();
        let _ = cx;
        page_enter(
            Page::Downloading,
            generation,
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(28.0))
                .child(role_icon("system_update_alt", 36.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(match &target {
                            Some(t) => format!("Preparing FolaMC {} ({})", t.version, t.verid),
                            None => "Preparing the update".to_string(),
                        }),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            "The updater opens with the update ready and replaces this install.",
                        ),
                )
                .when_some(error, |el, error| {
                    el.child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ERROR))
                            .child(error),
                    )
                }),
        )
    }
}

/// A small status chip for a card.
fn status_chip_text(label: &str, tone: ColorRole) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded_full()
        .bg(color(tone).opacity(0.16))
        .child(
            m3_type(div(), TypeRole::LabelMedium)
                .text_color(color(tone))
                .child(label.to_string()),
        )
}

#[cfg(test)]
mod tests {
    // No `use super::*` — see xml/render.rs for why.
    use super::{CardStatus, Page, UpdatePopup};
    use crate::launcher::update::{UpdateChannel, UpdateRelease};

    fn release(verid: u64) -> UpdateRelease {
        UpdateRelease {
            verid,
            version: format!("0.1.{verid}"),
            tag: format!("r{verid}"),
            date_added: None,
            body: String::new(),
            artifacts: Vec::new(),
        }
    }

    #[test]
    fn the_newest_release_is_the_highest_verid_whatever_the_order() {
        let mut popup = UpdatePopup::default();
        popup.releases = vec![release(3), release(7), release(5)];
        assert_eq!(popup.latest().map(|r| r.verid), Some(7));
        assert_eq!(
            popup
                .releases_newest_first()
                .iter()
                .map(|r| r.verid)
                .collect::<Vec<_>>(),
            vec![7, 5, 3]
        );
        assert!(UpdatePopup::default().latest().is_none());
    }

    #[test]
    fn entering_a_new_page_restarts_the_entrances() {
        let mut popup = UpdatePopup::default();
        popup.enter(Page::Checking, 10.0);
        let generation = popup.generation;
        popup.enter(Page::List, 20.0);
        assert_eq!(popup.generation, generation + 1);
        assert_eq!(popup.entered_ms, 20.0);
        // Re-entering the same page keeps the generation (no replay)
        // but still resets the clock.
        popup.enter(Page::List, 30.0);
        assert_eq!(popup.generation, generation + 1);
        assert_eq!(popup.entered_ms, 30.0);
    }

    #[test]
    fn selection_toggles_and_resolves() {
        let mut popup = UpdatePopup::default();
        popup.releases = vec![release(4), release(6)];
        popup.selected = Some(6);
        assert_eq!(popup.selected_release().map(|r| r.verid), Some(6));
        popup.selected = Some(99);
        assert!(popup.selected_release().is_none());
    }

    #[test]
    fn the_headline_names_the_channel() {
        let mut popup = UpdatePopup::default();
        popup.channel = UpdateChannel::Release;
        assert_eq!(popup.checking_headline(), "Checking Releases of Release");
        popup.channel = UpdateChannel::Beta;
        assert_eq!(popup.checking_headline(), "Checking Releases of Beta");
    }

    /// Status against the running build: the test binary is an unbaked
    /// Release build (DEFAULT_VERSION / VERID from src/version.rs), so
    /// the installed card is the one whose verid equals `verid()`.
    #[test]
    fn cards_are_classified_against_the_running_build() {
        let mut popup = UpdatePopup::default();
        popup.channel = UpdateChannel::Release;
        let verid = crate::version::verid();
        let installed = release(verid);
        let newer = release(verid + 1);
        let older = release(verid.saturating_sub(1));
        if verid > 1 {
            assert_eq!(popup.status(&older), CardStatus::Older);
        }
        assert_eq!(popup.status(&installed), CardStatus::Installed);
        assert_eq!(popup.status(&newer), CardStatus::Update);
        assert!(popup.is_update(&newer));
        assert!(!popup.is_update(&installed));
    }
}
