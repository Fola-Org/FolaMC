//! The popup of a Rust job: the steps with Cancel, a question, or what went
//! wrong with Retry.

use super::rust_job::{step_rows, JobKind, Question, RustJob};
use super::*;

impl JavaClientView {
    pub(super) fn render_rust_job_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let now_ms = self.now_ms();
        let Some(job) = self.rust_job.as_ref() else {
            return div().into_any_element();
        };
        let question = job.link.question().filter(|_| job.running);
        let (headline, body) = match &question {
            Some(question) => (question.title.to_string(), question_body(question)),
            None => (job_title(job), job_body(job, now_ms)),
        };
        let is_running = job.running;
        let is_cancelling = job.link.is_cancelled();
        let view = cx.entity().downgrade();
        let mut dialog = MaterialDialog::new("rust-job-dialog")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline(headline)
            .close_button("Close")
            .content(dialog_content(body))
            .dismiss_on_scrim(!is_running)
            .on_dismiss(move |_, cx| {
                let _ = view.update(cx, |this, cx| this.close_rust_job(cx));
            });
        dialog = match question {
            Some(question) => dialog
                .action(text_action("rust-job-no", "Cancel", cx, Self::close_rust_job))
                .action(
                    material_button("rust-job-yes", ButtonVariant::Filled)
                        .child(question.confirm)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(job) = &this.rust_job {
                                job.link.answer(&question, true);
                            }
                            cx.notify();
                        })),
                ),
            None if is_running => dialog
                // Minimizes the dialog; the job itself keeps running and
                // shows a live pill in the top bar.
                .action(text_action(
                    "rust-job-background",
                    if job.kind == JobKind::Prepare {
                        "Download in background"
                    } else {
                        "Continue in background"
                    },
                    cx,
                    Self::close_rust_job,
                ))
                .action(text_action(
                    "rust-job-cancel",
                    if is_cancelling { "Cancelling…" } else { "Cancel" },
                    cx,
                    |this, cx| {
                        if let Some(job) = &this.rust_job {
                            job.link.cancel();
                        }
                        cx.notify();
                    },
                )),
            None => dialog
                .action(text_action("rust-job-close", "Close", cx, Self::close_rust_job))
                .action(
                    material_button("rust-job-retry", ButtonVariant::Filled)
                        .icon(button_icon("refresh"))
                        .child("Retry")
                        .on_click(cx.listener(|this, _, _, cx| this.retry_rust_job(cx))),
                ),
        };
        self.dialog_layer("rust-job-dialog", dialog, Self::close_rust_job, cx)
    }
}

fn text_action(
    id: &'static str,
    label: &'static str,
    cx: &mut Context<JavaClientView>,
    action: impl Fn(&mut JavaClientView, &mut Context<JavaClientView>) + 'static,
) -> impl IntoElement {
    dialogs::hover_text_button(
        material_button(id, ButtonVariant::Text)
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| action(this, cx))),
    )
}

fn job_title(job: &RustJob) -> String {
    let title = job.kind.title();
    match job.error {
        Some(_) => format!("{title} — something went wrong"),
        None => title.to_string(),
    }
}

fn job_body(job: &RustJob, now_ms: f64) -> Div {
    let steps = step_rows(job.kind, &job.link.progress(), job.error.as_deref());
    div()
        .flex()
        .flex_col()
        .gap(rem(14.0))
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(job.name.clone()),
        )
        .child(preparing::render_steps(&steps, now_ms))
}

fn question_body(question: &Question) -> Div {
    let items = question.items.iter().map(|item| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(10.0))
            .child(role_icon("extension", 18.0, ColorRole::PRIMARY))
            .child(
                m3_type(div().flex_1().min_w_0(), TypeRole::TitleSmall)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(item.clone()),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap(rem(14.0))
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(question.text.clone()),
        )
        .when(!question.items.is_empty(), |body| {
            body.child(
                div()
                    .id("rust-job-question-items")
                    .max_h(px(220.0))
                    .overflow_y_scroll()
                    .p(rem(12.0))
                    .rounded(px(18.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .children(items),
            )
        })
}
