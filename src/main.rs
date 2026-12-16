mod mattermost;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, TitleBar, TITLE_BAR_HEIGHT,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    label::Label,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mattermost::LoginSuccess;

struct LoginApp {
    server_input: Entity<InputState>,
    login_id_input: Entity<InputState>,
    password_input: Entity<InputState>,
    password_visible: bool,
    is_loading: bool,
    error_message: Option<SharedString>,
    session: Option<LoginSuccess>,
    _subscriptions: Vec<Subscription>,
}

impl LoginApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let server_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://mm.indianic.com")
                .default_value("https://mm.indianic.com")
        });
        let login_id_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Email or username"));
        let password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter your password")
                .masked(true)
        });

        let subscriptions = vec![
            cx.subscribe_in(&server_input, window, Self::on_input_event),
            cx.subscribe_in(&login_id_input, window, Self::on_input_event),
            cx.subscribe_in(&password_input, window, Self::on_input_event),
        ];

        Self {
            server_input,
            login_id_input,
            password_input,
            password_visible: false,
            is_loading: false,
            error_message: None,
            session: None,
            _subscriptions: subscriptions,
        }
    }

    fn on_input_event(
        &mut self,
        _state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. }) {
            self.submit_login(window, cx);
        }
    }

    fn submit_login(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.is_loading {
            return;
        }

        let server_url = self.server_input.read(cx).value().to_string();
        let login_id = self.login_id_input.read(cx).value().to_string();
        let password = self.password_input.read(cx).value().to_string();

        self.is_loading = true;
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mattermost::login(&server_url, &login_id, &password) })
                .await;

            this.update(cx, |this, cx| {
                this.is_loading = false;
                match result {
                    Ok(session) => {
                        this.error_message = None;
                        this.session = Some(session);
                    }
                    Err(err) => {
                        this.error_message = Some(err.into());
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session = None;
        self.error_message = None;
        self.password_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().secondary_hover;
        let danger_bg = cx.theme().danger;
        let danger_fg = cx.theme().danger_foreground;

        TitleBar::new()
            .window_controls(false)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .h_full()
                    .items_center()
                    .justify_between()
                    .child(
                        Label::new("Mattermost")
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .h_flex()
                            .h_full()
                            .items_center()
                            .child(
                                div()
                                    .id("win-minimize")
                                    .flex()
                                    .w(TITLE_BAR_HEIGHT)
                                    .h_full()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.minimize_window();
                                    })
                                    .child(div().w(px(10.)).h(px(1.5)).bg(fg)),
                            )
                            .child(
                                div()
                                    .id("win-maximize")
                                    .flex()
                                    .w(TITLE_BAR_HEIGHT)
                                    .h_full()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.zoom_window();
                                    })
                                    .child(
                                        div()
                                            .w(px(10.))
                                            .h(px(10.))
                                            .border_1()
                                            .border_color(fg)
                                            .rounded(px(1.5)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("win-close")
                                    .flex()
                                    .w(TITLE_BAR_HEIGHT)
                                    .h_full()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(danger_bg).text_color(danger_fg))
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.remove_window();
                                    })
                                    .child(Label::new("×").text_base().font_medium()),
                            ),
                    ),
            )
    }

    fn render_login(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .w(px(400.))
            .p_6()
            .gap_4()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .shadow_md()
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Label::new("Mattermost Sign In")
                            .text_xl()
                            .font_semibold(),
                    )
                    .child(
                        Label::new("Sign in with your Mattermost credentials")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1p5()
                    .child(Label::new("Server URL").text_sm().font_medium())
                    .child(Input::new(&self.server_input).disabled(self.is_loading)),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1p5()
                    .child(Label::new("Email or Username").text_sm().font_medium())
                    .child(Input::new(&self.login_id_input).disabled(self.is_loading)),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1p5()
                    .child(Label::new("Password").text_sm().font_medium())
                    .child(
                        Input::new(&self.password_input)
                            .disabled(self.is_loading)
                            .suffix(
                                Button::new("toggle-password")
                                    .ghost()
                                    .xsmall()
                                    .label(if self.password_visible { "Hide" } else { "Show" })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.password_visible = !this.password_visible;
                                        let masked = !this.password_visible;
                                        this.password_input.update(cx, |state, cx| {
                                            state.set_masked(masked, window, cx);
                                        });
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .when_some(self.error_message.as_ref(), |this, err| {
                this.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().danger)
                        .bg(cx.theme().secondary)
                        .child(
                            Label::new("!")
                                .text_xs()
                                .font_bold()
                                .text_color(cx.theme().danger),
                        )
                        .child(
                            Label::new(err.clone())
                                .text_sm()
                                .text_color(cx.theme().danger),
                        ),
                )
            })
            .child(
                Button::new("sign-in")
                    .primary()
                    .w_full()
                    .label(if self.is_loading {
                        "Signing In..."
                    } else {
                        "Sign In"
                    })
                    .loading(self.is_loading)
                    .disabled(self.is_loading)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_login(window, cx))),
            )
    }

    fn render_welcome(&self, session: &LoginSuccess, cx: &mut Context<Self>) -> impl IntoElement {
        let display_name = session.user.display_name();

        div()
            .v_flex()
            .w(px(420.))
            .p_6()
            .gap_4()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .shadow_md()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().success)
                    .bg(cx.theme().secondary)
                    .child(
                        Label::new("✓")
                            .text_sm()
                            .font_bold()
                            .text_color(cx.theme().success),
                    )
                    .child(
                        Label::new(format!("Login Successful — Connected to {}", session.server_url))
                            .text_sm()
                            .text_color(cx.theme().success),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Label::new(format!("Welcome, {display_name}!"))
                            .text_2xl()
                            .font_semibold(),
                    )
                    .child(
                        Label::new(format!("@{}", session.user.username))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .when(!session.user.email.is_empty(), |this| {
                this.child(
                    Label::new(format!("Email: {}", session.user.email))
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .child(
                Label::new(format!("User ID: {}", session.user.id))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                Button::new("sign-out")
                    .w_full()
                    .label("Sign Out")
                    .on_click(cx.listener(|this, _, window, cx| this.sign_out(window, cx))),
            )
    }
}

impl Render for LoginApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .child(self.render_title_bar(cx))
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(match &self.session {
                        Some(session) => self.render_welcome(session, cx).into_any_element(),
                        None => self.render_login(cx).into_any_element(),
                    }),
            )
    }
}

fn main() {
    application()
        .with_assets(assets::AllAssets)
        .run(|cx| {
            init(cx);

            let bounds = Bounds::centered(None, size(px(520.0), px(580.0)), cx);
            open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..TitleBar::window_options()
                },
                cx,
                |window, cx| cx.new(|cx| LoginApp::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
