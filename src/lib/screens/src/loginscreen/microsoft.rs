//! Microsoft OAuth Device Code Login — content only, no card wrapper.

use gpui_kit::*;
use gpui_kit::component::{
    notification::NotificationType,
    WindowExt,
};
use gpui_kit_material::prelude::*;
use std::sync::mpsc::{self, TryRecvError};

use super::{LoginScreen, LoginView};
use crate::launcher::auth;
use folamc_ui_kit::m3pill::rgba_hex;

pub struct MicrosoftLogin {
    parent: WeakEntity<LoginView>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    device_code: Option<String>,
    #[allow(dead_code)]
    interval: u64,
    #[allow(dead_code)]
    expires_in: u64,
    status_msg: String,
    is_polling: bool,
    rx: Option<mpsc::Receiver<(u64, String)>>,
    generation: u64,
    code_anim: f32,
    last_frame_time: std::time::Instant,
    started: bool,
}

impl MicrosoftLogin {
    pub fn new(parent: WeakEntity<LoginView>) -> Self {
        Self {
            parent,
            user_code: None,
            verification_uri: None,
            device_code: None,
            interval: 5,
            expires_in: 900,
            status_msg: "Requesting code...".into(),
            is_polling: false,
            rx: None,
            generation: 0,
            code_anim: 0.0,
            last_frame_time: std::time::Instant::now(),
            started: false,
        }
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        self.rx = None;
        self.user_code = None;
        self.verification_uri = None;
        self.device_code = None;
        self.is_polling = false;
        self.generation = self.generation.wrapping_add(1);

        if let Some(parent) = self.parent.upgrade() {
            parent.update(cx, |view, cx| view.navigate_to(LoginScreen::Welcome, cx));
        }
    }

    fn start_auth(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let my_gen = self.generation;

        self.status_msg = "Requesting code...".into();
        self.is_polling = true;
        cx.notify();

        let (tx, rx) = mpsc::channel::<(u64, String)>();
        // The full device-code -> Xbox -> XSTS -> Minecraft chain lives in
        // `auth::spawn_device_flow`, shared with the account manager.
        auth::spawn_device_flow(my_gen, tx);

        // Poll the flow's messages (code / status / signed-in) on a light
        // timer so the UI always reflects the current step.
        cx.spawn(async move |this, cx| {
            loop {
                if this.upgrade().is_none() {
                    break;
                }
                let mut finished = false;
                loop {
                    match rx.try_recv() {
                        Ok((gen, msg)) => {
                            let _ = this.update(cx, |this, cx| {
                                if this.generation != gen {
                                    return;
                                }
                                if let Some(code) = msg.strip_prefix("CODE:") {
                                    if let Some((user_code, uri)) = code.split_once(':') {
                                        this.user_code = Some(user_code.to_string());
                                        this.verification_uri = Some(uri.to_string());
                                        this.status_msg = "Waiting for you to sign in...".into();
                                    }
                                } else if let Some(status) = msg.strip_prefix("STATUS:") {
                                    this.status_msg = status.to_string();
                                } else if let Some(_name) = msg.strip_prefix("SIGNED_IN:") {
                                    this.is_polling = false;
                                    this.rx = None;
                                    if let Some(parent) = this.parent.upgrade() {
                                        parent.update(cx, |login, cx| {
                                            login.complete_sign_in(cx);
                                        });
                                    }
                                    finished = true;
                                }
                                cx.notify();
                            });
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            finished = true;
                            break;
                        }
                    }
                }
                if finished {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
            }
        })
        .detach();
    }
}

impl Render for MicrosoftLogin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_now = std::time::Instant::now();
        let dt = frame_now
            .duration_since(self.last_frame_time)
            .as_secs_f32();
        self.last_frame_time = frame_now;

        if !self.started {
            self.started = true;
            self.start_auth(cx);
        }

        if self.user_code.is_some() && self.code_anim < 1.0 {
            self.code_anim = (self.code_anim + dt * 5.0).min(1.0);
            window.request_animation_frame();
        }
        let reveal = 1.0 - (1.0 - self.code_anim).powi(3);
        let code_slide = 10.0 * (1.0 - reveal);

        let code = self.user_code.clone().unwrap_or_else(|| "LOADING".into());

        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(super::ms_logo(21.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba_hex(0xCFC6FF, 1.0))
                            .child("Microsoft account"),
                    ),
            )
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Sign in to play"),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("FolaMC needs a Microsoft account that owns Minecraft: Java Edition, like other launchers."),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("No Minecraft install needed: FolaMC downloads it from Mojang for your account."),
            )
            .child(
                div()
                    .w_full()
                    .mt(px(8.0 + code_slide))
                    .bg(rgba_hex(0x5B5FC7, 0.16))
                    .rounded(px(16.0))
                    .p(px(18.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child("Open microsoft.com/link in your browser and enter this code:"),
                            )
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .text_color(rgba_hex(0xCFC6FF, 1.0))
                                    .child(code.clone()),
                            ),
                    )
                    .child(
                        material_button("copy-code", ButtonVariant::Outlined)
                            .child("Copy code")
                            .on_click(cx.listener({
                                let c = code.clone();
                                move |_, _: &ClickEvent, window: &mut Window, cx: &mut Context<MicrosoftLogin>| {
                                    cx.write_to_clipboard(c.clone().into());
                                    window.push_notification(
                                        (NotificationType::Success, format!("Code {} copied!", c)),
                                        cx,
                                    );
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Open this link in a private window to pick another account."),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .child(div().flex_1().child(div().w_full().child(
                        material_button("copy-link", ButtonVariant::Outlined)
                            .child("Copy link")
                            .on_click(cx.listener(|_, _: &ClickEvent, window: &mut Window, cx: &mut Context<MicrosoftLogin>| {
                                cx.write_to_clipboard("https://microsoft.com/link".to_string().into());
                                window.push_notification(
                                    (NotificationType::Success, "Link copied!"),
                                    cx,
                                );
                            })),
                    )))
                    .child(div().flex_1().child(div().w_full().child(
                        material_button("diff-account", ButtonVariant::Outlined)
                            .child("Use a different Microsoft account")
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url("https://login.live.com/logout.srf");
                                cx.open_url("https://microsoft.com/link");
                            })),
                    ))),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(16.0))
                    .mt(px(8.0))
                    .child(
                        material_button("open-link", ButtonVariant::Filled)
                            .child("Open link")
                            .on_click(cx.listener({
                                let c = code.clone();
                                move |this, _: &ClickEvent, _, cx: &mut Context<MicrosoftLogin>| {
                                    cx.write_to_clipboard(c.clone().into());
                                    this.status_msg = "Code copied! Opening browser...".into();
                                    cx.notify();
                                    cx.open_url("https://microsoft.com/link");
                                }
                            })),
                    )
                    .child(
                        material_button("not-now", ButtonVariant::Text)
                            .child("Not now")
                            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(self.status_msg.clone()),
            )
    }
}
