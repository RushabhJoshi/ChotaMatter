mod account;
mod app_menu;
mod autostart;
mod chat;
mod close_lifecycle;
mod composer;
mod custom_status;
mod desktop;
mod desktop_settings;
mod desktop_shell;
mod http_bridge;
mod icons;
mod keywords;
mod links;
mod mattermost;
mod notifications;
mod popout;
mod profile;
mod search;
mod servers;
mod settings;
mod shell_runtime;
mod shortcuts;
mod sidebar;
mod single_instance;
mod sound;
mod tray_icons;
mod wake_channel;
mod websocket;
mod window_bounds;
mod zoom;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT, TitleBar,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    label::Label,
    message_scroller::MessageScrollerState,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mattermost::{
    ClientLicense, LoginSuccess, MattermostUser, Preference, ServerClientConfig, SidebarCategory,
    Team, TeamSidebarData, build_sidebar_sections_with_display,
};

const DEFAULT_WINDOW_WIDTH: f32 = window_bounds::DEFAULT_WINDOW_WIDTH as f32;
const DEFAULT_WINDOW_HEIGHT: f32 = window_bounds::DEFAULT_WINDOW_HEIGHT as f32;

#[derive(Clone)]
pub(crate) enum AvatarState {
    Loading,
    Ready(Arc<gpui_kit::Image>),
    Failed,
}

#[derive(Clone)]
pub(crate) enum FilePreviewState {
    Loading,
    Ready(Arc<gpui_kit::RenderImage>),
    Failed,
}

fn detect_image_format(content_type: Option<&str>, bytes: &[u8]) -> Option<gpui_kit::ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(gpui_kit::ImageFormat::Png);
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some(gpui_kit::ImageFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(gpui_kit::ImageFormat::Gif);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(gpui_kit::ImageFormat::Webp);
    }
    if bytes.starts_with(b"BM") {
        return Some(gpui_kit::ImageFormat::Bmp);
    }
    if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
        return Some(gpui_kit::ImageFormat::Tiff);
    }
    if bytes.starts_with(b"\x00\x00\x01\x00") {
        return Some(gpui_kit::ImageFormat::Ico);
    }
    if let Some(mime) = content_type
        && let Some(fmt) = gpui_kit::ImageFormat::from_mime_type(mime)
    {
        return Some(fmt);
    }
    None
}

fn decode_fetched_image(
    fetched: mattermost::FetchedImage,
    svg_renderer: &gpui_kit::SvgRenderer,
) -> Option<Arc<gpui_kit::RenderImage>> {
    let format = detect_image_format(fetched.content_type.as_deref(), &fetched.bytes)?;
    gpui_kit::Image::from_bytes(format, fetched.bytes)
        .to_image_data(svg_renderer.clone())
        .ok()
}

fn post_needs_file_hydration(post: &mattermost::Post) -> bool {
    !post.file_ids.is_empty()
        && post
            .metadata
            .as_ref()
            .is_none_or(|meta| meta.files.is_empty())
}

struct PendingJump {
    channel_id: String,
    thread_root_id: Option<String>,
    post_id: Option<String>,
}

/// Heavy workspace caches for a single visible **Server** (`ADR-0004`).
/// Resident while the **Server** is active in the main window or holds at least
/// one open **Popout Window** visibility reference in **Server Runtime**.
#[derive(Default)]
pub(crate) struct ServerWorkspaceCache {
    pub(crate) teams: Vec<Team>,
    pub(crate) chat_caches: HashMap<String, chat::ChannelChatCache>,
    pub(crate) channels_by_id: HashMap<String, mattermost::Channel>,
    pub(crate) in_flight_channel_fetches: HashSet<String>,
    pub(crate) users_by_id: HashMap<String, MattermostUser>,
    pub(crate) avatars: HashMap<String, AvatarState>,
    pub(crate) file_previews: HashMap<String, FilePreviewState>,
    pub(crate) image_preview_overrides: HashMap<String, bool>,
    pub(crate) in_flight_status_fetches: HashSet<String>,
    pub(crate) active_timeline: Arc<Vec<chat::TimelineRow>>,
    pub(crate) active_thread: Option<chat::ActiveThreadState>,
    pub(crate) expanded_post_ids: HashSet<String>,
}

impl ServerWorkspaceCache {
    fn clear_heavy(&mut self) {
        self.chat_caches.clear();
        self.channels_by_id.clear();
        self.in_flight_channel_fetches.clear();
        self.users_by_id.clear();
        self.avatars.clear();
        self.file_previews.clear();
        self.image_preview_overrides.clear();
        self.in_flight_status_fetches.clear();
        self.active_timeline = Arc::new(Vec::new());
        self.expanded_post_ids.clear();
    }
}

/// Holds the strong [`Entity<LoginApp>`] at the GPUI `App` level so **Server Runtime**,
/// WebSockets, notifications, IPC, and live **Popout Windows** survive closing the
/// **Main Window** under `QuitMode::Explicit` (`ADR-0007`).
#[allow(dead_code)]
struct HeadlessShellGlobal(Entity<LoginApp>);

impl Global for HeadlessShellGlobal {}

/// Window-bound inputs, composers, and subscriptions attached to a live **Main Window**.
///
/// Created in [`LoginApp::attach_main_window`] and dropped in [`LoginApp::detach_main_window`]
/// so `LoginApp` can initialize headlessly and recreate the **Main Window** cleanly on Linux.
pub(crate) struct MainWindowViews {
    pub(crate) server_input: Entity<InputState>,
    pub(crate) login_id_input: Entity<InputState>,
    pub(crate) password_input: Entity<InputState>,
    pub(crate) filter_input: Entity<InputState>,
    pub(crate) channel_composer: composer::ComposerState,
    pub(crate) thread_composer: composer::ComposerState,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) post_emoji_query_input: Entity<InputState>,
    pub(crate) forward_channel_filter_input: Entity<InputState>,
    pub(crate) forward_comment_input: Entity<InputState>,
    pub(crate) timezone_search_input: Entity<InputState>,
    pub(crate) auto_responder_message_input: Entity<InputState>,
    pub(crate) mention_keywords_input: Entity<InputState>,
    pub(crate) highlight_keywords_input: Entity<InputState>,
    pub(crate) profile_first_name_input: Entity<InputState>,
    pub(crate) profile_last_name_input: Entity<InputState>,
    pub(crate) profile_username_input: Entity<InputState>,
    pub(crate) profile_nickname_input: Entity<InputState>,
    pub(crate) profile_position_input: Entity<InputState>,
    pub(crate) profile_email_input: Entity<InputState>,
    pub(crate) profile_current_password_input: Entity<InputState>,
    pub(crate) profile_new_password_input: Entity<InputState>,
    pub(crate) profile_confirm_password_input: Entity<InputState>,
    pub(crate) dnd_custom_date_input: Entity<InputState>,
    pub(crate) dnd_custom_time_input: Entity<InputState>,
    pub(crate) custom_status_text_input: Entity<InputState>,
    pub(crate) custom_status_emoji_query_input: Entity<InputState>,
    pub(crate) custom_status_date_input: Entity<InputState>,
    pub(crate) custom_status_time_input: Entity<InputState>,
    pub(crate) add_server_url_input: Entity<InputState>,
    pub(crate) add_server_name_input: Entity<InputState>,
    pub(crate) edit_server_url_input: Entity<InputState>,
    pub(crate) edit_server_name_input: Entity<InputState>,
    pub(crate) app_menu_bar: Entity<gpui_kit::component::menu::AppMenuBar>,
    pub(crate) app_menu_ui: app_menu::AppMenuUiState,
    _subscriptions: Vec<Subscription>,
}

pub(crate) struct LoginApp {
    pub(crate) desktop: desktop::DesktopLifecycle,
    password_visible: bool,
    is_loading: bool,
    is_restoring_session: bool,
    error_message: Option<SharedString>,
    login_notice: Option<SharedString>,
    http_client: mattermost::MattermostClient,
    active_session: Option<mattermost::ServerSession>,
    pub(crate) session: Option<LoginSuccess>,
    pub(crate) teams: Vec<Team>,
    pub(crate) active_team_id: Option<String>,
    pub(crate) preferences: Vec<Preference>,
    pub(crate) server_client_config: ServerClientConfig,
    pub(crate) client_license: ClientLicense,
    pub(crate) sidebar_data: Option<TeamSidebarData>,
    pub(crate) sidebar_loading: bool,
    pub(crate) sidebar_error: Option<SharedString>,
    pub(crate) selected_channel_id: Option<String>,
    pub(crate) filter_query: String,
    pub(crate) unread_only: bool,
    pub(crate) workspace_caches: HashMap<servers::ServerId, ServerWorkspaceCache>,
    pub(crate) message_scroller: Entity<MessageScrollerState>,
    pub(crate) thread_scroller: ScrollHandle,
    pending_jump: Option<PendingJump>,
    pub(crate) channel_composer_key: Option<String>,
    pub(crate) thread_composer_key: Option<String>,
    pub(crate) composer_drafts: HashMap<String, composer::ComposerDraft>,
    pub(crate) custom_emojis: Vec<mattermost::CustomEmoji>,
    pub(crate) hovered_post_key: Option<String>,
    pub(crate) quick_reaction_emojis: Vec<String>,
    pub(crate) post_overlay: Option<chat::PostOverlayState>,
    pub(crate) post_emoji_query: String,
    pub(crate) post_emoji_category: Option<composer::EmojiCategory>,
    pub(crate) forward_modal: Option<chat::ForwardModalState>,
    pub(crate) forward_channel_filter: String,
    pub(crate) timezone_search_query: String,
    pub(crate) profile_modal: Option<profile::ProfileModalState>,
    pub(crate) user_settings_modal: Option<settings::UserSettingsModalState>,
    pub(crate) account_menu: account::AccountMenuState,
    pub(crate) custom_status_modal: Option<custom_status::CustomStatusModalState>,
    pub(crate) search: search::SearchState,
    pub(crate) toast_message: Option<(SharedString, bool, u64)>,
    pub(crate) toast_seq: u64,
    pub(crate) own_status: Option<String>,
    pub(crate) own_dnd_end_time: Option<i64>,
    window_is_active: bool,
    notification_click_tx: wake_channel::Sender<notifications::NotificationClickTarget>,
    pub(crate) server_runtime: servers::ServerRuntime,
    ws_handles: HashMap<servers::ServerId, websocket::WebSocketClientHandle>,
    pub(crate) server_switcher: servers::ServerSwitcherState,
    pub(crate) tab_drag: Option<servers::TabDragState>,
    pub(crate) add_server_form: servers::AddServerFormState,
    add_server_syncing_name: bool,
    pub(crate) edit_server_form: servers::EditServerFormState,
    edit_server_syncing_name: bool,
    pub(crate) server_confirm_action: Option<servers::ServerConfirmAction>,
    pending_server_nav: Option<servers::ServerNavigationState>,
    pending_dock_rhs: Option<(servers::ServerId, servers::PopoutTarget)>,
    pending_focus_post_id: Option<String>,
    pending_tab_scroll_offset: Option<(String, servers::TabScrollOffset)>,
    pub(crate) highlighted_post_id: Option<(String, u64)>,
    highlight_seq: u64,
    url_preview: links::UrlPreviewState,
    pub(crate) url_hover_bridge: links::UrlHoverBridge,
    pub(crate) main_views: Option<MainWindowViews>,
    pub(crate) main_window_handle: Option<AnyWindowHandle>,
    bounds_tracker: window_bounds::MainWindowBoundsTracker,
    pub(crate) close_lifecycle: close_lifecycle::CloseLifecycleState,
    pub(crate) shell_coordinator: shell_runtime::HeadlessShellCoordinator,
    pub(crate) desktop_shell_coordinator: desktop_shell::DesktopShellCoordinator,
    desktop_shell_port: Option<Arc<dyn desktop_shell::DesktopShellPort>>,
    pub(crate) desktop_settings_modal: desktop_settings::DesktopSettingsModalState,
    popout_epoch: std::time::Instant,
    popout_handles: HashMap<servers::ViewId, (AnyWindowHandle, Entity<popout::PopoutWindowApp>)>,
    closing_all_popouts: bool,
    _app_subscriptions: Vec<Subscription>,
}

type AfterMainWindowOpen =
    Box<dyn FnOnce(&mut LoginApp, &mut Window, &mut Context<LoginApp>) + 'static>;

impl LoginApp {
    pub(crate) fn views(&self) -> &MainWindowViews {
        self.main_views
            .as_ref()
            .expect("main window views must be attached while rendering")
    }

    pub(crate) fn views_mut(&mut self) -> &mut MainWindowViews {
        self.main_views
            .as_mut()
            .expect("main window views must be attached while rendering")
    }

    fn new_headless(
        cx: &mut Context<Self>,
        desktop: desktop::DesktopLifecycle,
        bounds_tracker: window_bounds::MainWindowBoundsTracker,
        single_instance_rx: Option<wake_channel::Receiver<single_instance::InstanceMessage>>,
    ) -> Self {
        let config_path = desktop.config_path();
        let cred_store = servers::KeyringCredentialStore::new(desktop.credential_scope());
        let mut app = Self::new_headless_with_runtime(
            cx,
            desktop,
            mattermost::MattermostClient::new(),
            servers::ServerRuntime::empty(
                servers::RuntimeConfig::with_path(config_path),
                Box::new(cred_store),
            ),
            bounds_tracker,
        );
        if let Some(rx) = single_instance_rx {
            cx.spawn(async move |this, cx| {
                while let Some(batch) = rx.recv_batch().await {
                    for message in batch {
                        let Some(entity) = this.upgrade() else {
                            return;
                        };
                        let _ = cx.update(|cx| {
                            Self::activate_or_reopen_with(entity, cx, move |app, window, cx| {
                                if let single_instance::InstanceMessage::OpenDeepLink(url) = message
                                {
                                    app.handle_deep_link(&url, Some(window), cx);
                                }
                            });
                        });
                    }
                }
            })
            .detach();
        }
        if let Some(url) = app.desktop.take_pending_deep_link() {
            app.handle_deep_link(&url, None, cx);
        }
        app.restore_saved_session(cx);
        app.refresh_app_menus(cx);
        app
    }

    fn new_headless_with_runtime(
        cx: &mut Context<Self>,
        desktop: desktop::DesktopLifecycle,
        http_client: mattermost::MattermostClient,
        server_runtime: servers::ServerRuntime,
        bounds_tracker: window_bounds::MainWindowBoundsTracker,
    ) -> Self {
        let message_scroller =
            cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(ListAlignment::Bottom));
        let self_for_close = cx.entity().downgrade();
        let app_subscriptions = vec![
            cx.observe(&message_scroller, |_, _, cx| cx.notify()),
            cx.on_app_quit(|this, _cx| {
                this.close_lifecycle.mark_will_quit();
                this.record_and_flush_window_bounds(None);
                this.teardown_desktop_shell();
                async {}
            }),
            cx.on_window_closed(move |cx, window_id| {
                // Defer to avoid re-entering `LoginApp` when `window.remove_window()` runs
                // synchronously inside `close_all_popouts_and_quit` during explicit Quit.
                let entity = self_for_close.clone();
                cx.defer(move |cx| {
                    let _ = entity.update(cx, |app, cx| {
                        if app
                            .main_window_handle
                            .is_some_and(|handle| handle.window_id() == window_id)
                        {
                            app.detach_main_window(window_id, cx);
                        }
                    });
                });
            }),
        ];

        let (notification_click_tx, notification_click_rx) =
            wake_channel::channel::<notifications::NotificationClickTarget>();
        cx.spawn(async move |this, cx| {
            while let Some(batch) = notification_click_rx.recv_batch().await {
                for target in batch {
                    let Some(entity) = this.upgrade() else {
                        return;
                    };
                    let _ = cx.update(|cx| {
                        Self::activate_or_reopen_with(entity, cx, move |app, window, cx| {
                            app.navigate_to_notification(target, Some(window), cx);
                        });
                    });
                }
            }
        })
        .detach();

        Self {
            desktop,
            password_visible: false,
            is_loading: false,
            is_restoring_session: true,
            error_message: None,
            login_notice: None,
            http_client,
            active_session: None,
            session: None,
            teams: Vec::new(),
            active_team_id: None,
            preferences: Vec::new(),
            server_client_config: ServerClientConfig::default(),
            client_license: ClientLicense::default(),
            sidebar_data: None,
            sidebar_loading: false,
            sidebar_error: None,
            selected_channel_id: None,
            filter_query: String::new(),
            unread_only: false,
            workspace_caches: HashMap::new(),
            message_scroller,
            thread_scroller: ScrollHandle::new(),
            pending_jump: None,
            channel_composer_key: None,
            thread_composer_key: None,
            composer_drafts: HashMap::new(),
            custom_emojis: Vec::new(),
            hovered_post_key: None,
            quick_reaction_emojis: vec![
                "+1".to_string(),
                "birthday".to_string(),
                "tada".to_string(),
            ],
            post_overlay: None,
            post_emoji_query: String::new(),
            post_emoji_category: None,
            forward_modal: None,
            forward_channel_filter: String::new(),
            timezone_search_query: String::new(),
            profile_modal: None,
            user_settings_modal: None,
            account_menu: account::AccountMenuState::default(),
            custom_status_modal: None,
            search: search::SearchState::new(),
            toast_message: None,
            toast_seq: 0,
            own_status: None,
            own_dnd_end_time: None,
            window_is_active: false,
            notification_click_tx,
            server_runtime,
            ws_handles: HashMap::new(),
            server_switcher: servers::ServerSwitcherState::default(),
            tab_drag: None,
            add_server_form: servers::AddServerFormState::default(),
            add_server_syncing_name: false,
            edit_server_form: servers::EditServerFormState::default(),
            edit_server_syncing_name: false,
            server_confirm_action: None,
            pending_server_nav: None,
            pending_dock_rhs: None,
            pending_focus_post_id: None,
            pending_tab_scroll_offset: None,
            highlighted_post_id: None,
            highlight_seq: 0,
            url_preview: links::UrlPreviewState::default(),
            url_hover_bridge: links::UrlHoverBridge::default(),
            main_views: None,
            main_window_handle: None,
            bounds_tracker,
            close_lifecycle: close_lifecycle::CloseLifecycleState::new(false),
            shell_coordinator: shell_runtime::HeadlessShellCoordinator::new(false),
            desktop_shell_coordinator: desktop_shell::DesktopShellCoordinator::new(
                close_lifecycle::ClosePlatform::current(),
                desktop_shell::DEFAULT_APP_NAME,
            ),
            desktop_shell_port: None,
            desktop_settings_modal: desktop_settings::DesktopSettingsModalState::default(),
            popout_epoch: std::time::Instant::now(),
            popout_handles: HashMap::new(),
            closing_all_popouts: false,
            _app_subscriptions: app_subscriptions,
        }
    }

    #[cfg(test)]
    fn new_with_runtime(
        window: &mut Window,
        cx: &mut Context<Self>,
        desktop: desktop::DesktopLifecycle,
        http_client: mattermost::MattermostClient,
        server_runtime: servers::ServerRuntime,
    ) -> Self {
        let snap = snapshot_window_bounds(window);
        let initial = window_bounds::SavedWindowBounds {
            x: snap.x,
            y: snap.y,
            width: snap.width,
            height: snap.height,
            maximized: false,
        };
        let tracker = window_bounds::MainWindowBoundsTracker::new(
            initial,
            window_bounds::StartupWindowMode::Windowed,
            None,
        );
        let mut app =
            Self::new_headless_with_runtime(cx, desktop, http_client, server_runtime, tracker);
        app.attach_main_window(window, cx);
        app
    }

    pub(crate) fn attach_main_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_rem_size(px(self.desktop.rem_size_px()));
        let active_server_url = self
            .server_runtime
            .active_server()
            .map(|s| s.url.clone())
            .unwrap_or_else(|| "https://mm.indianic.com".to_string());
        let filter_value = self.filter_query.clone();
        let search_value = self.search.query.clone();
        let send_mode = self.advanced_settings().send_on_ctrl_enter;

        let server_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://mm.indianic.com")
                .default_value(active_server_url)
        });
        let login_id_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Email or username"));
        let password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter your password")
                .masked(true)
        });
        let add_server_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://mattermost.example.com"));
        let add_server_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Server display name"));
        let edit_server_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://mattermost.example.com"));
        let edit_server_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Server display name"));
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Find channels or DMs...")
                .default_value(filter_value)
        });
        let mut channel_composer = composer::ComposerState::new("Write a message...", window, cx);
        let mut thread_composer =
            composer::ComposerState::new("Reply to this thread...", window, cx);
        channel_composer.sync_submit_on_enter(send_mode, cx);
        thread_composer.sync_submit_on_enter(send_mode, cx);
        if let Some(key) = self.channel_composer_key.as_deref()
            && let Some(draft) = self.composer_drafts.get(key).cloned()
        {
            channel_composer.apply_draft(Some(draft), window, cx);
        }
        if let Some(key) = self.thread_composer_key.as_deref()
            && let Some(draft) = self.composer_drafts.get(key).cloned()
        {
            thread_composer.apply_draft(Some(draft), window, cx);
        }
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search messages (from:, in:, on:, before:, after:)")
                .default_value(search_value)
        });
        let post_emoji_query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search emojis..."));
        let forward_channel_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search channels or people..."));
        let forward_comment_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Add an optional message..."));
        let timezone_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search timezones (e.g. New_York, Tokyo)...")
        });
        let auto_responder_message_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Message"));
        let mention_keywords_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Enter keywords separated by commas...")
        });
        let highlight_keywords_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Enter keywords separated by commas...")
        });
        let custom_status_text_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("What's your status?"));
        let custom_status_emoji_query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search emoji..."));
        let custom_status_date_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let custom_status_time_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("HH:MM"));
        let profile_first_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("First name"));
        let profile_last_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Last name"));
        let profile_username_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Username"));
        let profile_nickname_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Nickname"));
        let profile_position_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Position"));
        let profile_email_input = cx.new(|cx| InputState::new(window, cx).placeholder("Email"));
        let profile_current_password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Current password")
                .masked(true)
        });
        let profile_new_password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("New password")
                .masked(true)
        });
        let profile_confirm_password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Confirm new password")
                .masked(true)
        });
        let dnd_custom_date_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let dnd_custom_time_input = cx.new(|cx| InputState::new(window, cx).placeholder("HH:MM"));

        let subscriptions = vec![
            cx.subscribe_in(&server_input, window, Self::on_input_event),
            cx.subscribe_in(&login_id_input, window, Self::on_input_event),
            cx.subscribe_in(&password_input, window, Self::on_input_event),
            cx.subscribe_in(&filter_input, window, Self::on_filter_event),
            cx.subscribe_in(
                &channel_composer.input,
                window,
                Self::on_channel_composer_event,
            ),
            cx.subscribe_in(
                &thread_composer.input,
                window,
                Self::on_thread_composer_event,
            ),
            cx.subscribe_in(
                &channel_composer.emoji_query_input,
                window,
                Self::on_channel_emoji_query_event,
            ),
            cx.subscribe_in(
                &thread_composer.emoji_query_input,
                window,
                Self::on_thread_emoji_query_event,
            ),
            cx.subscribe_in(
                &channel_composer.gif_query_input,
                window,
                Self::on_channel_gif_query_event,
            ),
            cx.subscribe_in(
                &thread_composer.gif_query_input,
                window,
                Self::on_thread_gif_query_event,
            ),
            cx.subscribe_in(
                &post_emoji_query_input,
                window,
                Self::on_post_emoji_query_event,
            ),
            cx.subscribe_in(
                &forward_channel_filter_input,
                window,
                Self::on_forward_filter_event,
            ),
            cx.subscribe_in(
                &timezone_search_input,
                window,
                Self::on_timezone_search_event,
            ),
            cx.subscribe_in(
                &auto_responder_message_input,
                window,
                Self::on_auto_responder_message_event,
            ),
            cx.subscribe_in(
                &custom_status_text_input,
                window,
                Self::on_custom_status_text_event,
            ),
            cx.subscribe_in(
                &custom_status_emoji_query_input,
                window,
                Self::on_custom_status_emoji_query_event,
            ),
            cx.subscribe_in(
                &custom_status_date_input,
                window,
                Self::on_custom_status_date_event,
            ),
            cx.subscribe_in(
                &custom_status_time_input,
                window,
                Self::on_custom_status_time_event,
            ),
            cx.subscribe_in(
                &profile_first_name_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(
                &profile_last_name_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(
                &profile_username_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(
                &profile_nickname_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(
                &profile_position_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(&profile_email_input, window, Self::on_profile_input_event),
            cx.subscribe_in(
                &profile_current_password_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(
                &profile_new_password_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(
                &profile_confirm_password_input,
                window,
                Self::on_profile_input_event,
            ),
            cx.subscribe_in(&search_input, window, Self::on_search_input_event),
            cx.subscribe_in(&add_server_url_input, window, Self::on_add_server_url_event),
            cx.subscribe_in(
                &add_server_name_input,
                window,
                Self::on_add_server_name_event,
            ),
            cx.subscribe_in(
                &edit_server_url_input,
                window,
                Self::on_edit_server_url_event,
            ),
            cx.subscribe_in(
                &edit_server_name_input,
                window,
                Self::on_edit_server_name_event,
            ),
            cx.observe(&channel_composer.input, |this, _, cx| {
                let mode = this.advanced_settings().send_on_ctrl_enter;
                if let Some(views) = this.main_views.as_mut() {
                    views.channel_composer.sync_submit_on_enter(mode, cx);
                }
            }),
            cx.observe(&thread_composer.input, |this, _, cx| {
                let mode = this.advanced_settings().send_on_ctrl_enter;
                if let Some(views) = this.main_views.as_mut() {
                    views.thread_composer.sync_submit_on_enter(mode, cx);
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.record_window_bounds_and_schedule_save(window, cx);
            }),
            cx.observe_window_appearance(window, |this, _window, cx| {
                this.handle_system_appearance_changed(cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    if let Some(views) = this.main_views.as_mut() {
                        views.app_menu_ui.reset_alt_tracker();
                    }
                    this.clear_url_preview(cx);
                    this.record_and_flush_window_bounds(Some(window));
                }
            }),
        ];

        let self_for_close = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            self_for_close
                .update(cx, |app, cx| {
                    app.request_main_window_close(Some(window), cx)
                })
                .unwrap_or(true)
        });

        self.main_views = Some(MainWindowViews {
            server_input,
            login_id_input,
            password_input,
            filter_input,
            channel_composer,
            thread_composer,
            search_input,
            post_emoji_query_input,
            forward_channel_filter_input,
            forward_comment_input,
            timezone_search_input,
            auto_responder_message_input,
            mention_keywords_input,
            highlight_keywords_input,
            profile_first_name_input,
            profile_last_name_input,
            profile_username_input,
            profile_nickname_input,
            profile_position_input,
            profile_email_input,
            profile_current_password_input,
            profile_new_password_input,
            profile_confirm_password_input,
            dnd_custom_date_input,
            dnd_custom_time_input,
            custom_status_text_input,
            custom_status_emoji_query_input,
            custom_status_date_input,
            custom_status_time_input,
            add_server_url_input,
            add_server_name_input,
            edit_server_url_input,
            edit_server_name_input,
            app_menu_bar: gpui_kit::component::menu::AppMenuBar::new(cx),
            app_menu_ui: app_menu::AppMenuUiState::default(),
            _subscriptions: subscriptions,
        });
        self.main_window_handle = Some(window.window_handle());
        self.window_is_active = window.is_window_active();
        self.shell_coordinator.on_main_window_attached();
        #[cfg(target_os = "windows")]
        if let Some(port) = self.desktop_shell_port.clone() {
            let hwnd = raw_window_handle::HasWindowHandle::window_handle(window)
                .ok()
                .and_then(|h| match h.as_raw() {
                    raw_window_handle::RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
                    _ => None,
                });
            port.set_main_window_hwnd(hwnd);
            self.desktop_shell_coordinator.update_badge(
                &self.server_runtime.shell_badges(),
                self.desktop.settings().show_unread_badge,
                port.as_ref(),
            );
        }
        cx.notify();
    }

    pub(crate) fn detach_main_window(&mut self, window_id: WindowId, cx: &mut Context<Self>) {
        if self
            .main_window_handle
            .is_some_and(|handle| handle.window_id() != window_id)
        {
            return;
        }
        #[cfg(target_os = "windows")]
        if let Some(port) = self.desktop_shell_port.as_ref() {
            port.set_main_window_hwnd(None);
        }
        self.main_window_handle = None;
        self.main_views = None;
        self.window_is_active = false;
        let _ = self
            .shell_coordinator
            .on_main_window_detached(close_lifecycle::ClosePlatform::current());
        cx.notify();
    }

    pub(crate) fn set_tray_active(&mut self, tray_active: bool, cx: &mut Context<Self>) {
        self.close_lifecycle.set_tray_active(tray_active);
        self.desktop_settings_modal.set_tray_active(tray_active);
        if let Some(next_mode) = self.shell_coordinator.set_tray_active(tray_active) {
            cx.set_quit_mode(next_mode.to_gpui_quit_mode());
        }
        cx.notify();
    }

    pub(crate) fn install_desktop_shell(
        &mut self,
        port: Arc<dyn desktop_shell::DesktopShellPort>,
        event_rx: Option<wake_channel::Receiver<desktop_shell::TrayEvent>>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.desktop_shell_port = Some(port);
        if let Some(rx) = event_rx {
            cx.spawn(async move |this, cx| {
                while let Some(batch) = rx.recv_batch().await {
                    for event in batch {
                        let Some(entity) = this.upgrade() else {
                            return;
                        };
                        let _ = cx.update(|cx| {
                            Self::dispatch_tray_event(entity, event, cx);
                        });
                    }
                }
            })
            .detach();
        }
        self.sync_desktop_shell(cx)
    }

    pub(crate) fn teardown_desktop_shell(&mut self) {
        if let Some(port) = self.desktop_shell_port.take() {
            port.shutdown();
        }
    }

    pub(crate) fn build_tray_menu_spec(&self) -> Vec<desktop_shell::TrayMenuItemSpec> {
        let servers: Vec<(servers::ServerId, String)> = self
            .server_runtime
            .switcher_snapshot()
            .rows
            .into_iter()
            .map(|row| {
                let name = row.name.trim();
                let label = if name.is_empty() {
                    row.url.trim().to_string()
                } else {
                    name.to_string()
                };
                (row.id, label)
            })
            .collect();
        desktop_shell::build_tray_menu_spec(&servers, close_lifecycle::ClosePlatform::current())
    }

    pub(crate) fn sync_desktop_shell(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(port) = self.desktop_shell_port.clone() else {
            return self.close_lifecycle.tray_active();
        };
        let badges = self.server_runtime.shell_badges();
        let menu = self.build_tray_menu_spec();
        let tray_active = self.desktop_shell_coordinator.sync(
            self.desktop.settings(),
            &badges,
            menu,
            port.as_ref(),
        );
        self.set_tray_active(tray_active, cx);
        tray_active
    }

    pub(crate) fn refresh_tray_menu(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.desktop_shell_port.clone() else {
            return;
        };
        let menu = self.build_tray_menu_spec();
        let tray_active = self.desktop_shell_coordinator.on_menu_changed(
            self.desktop.settings(),
            menu,
            port.as_ref(),
        );
        self.set_tray_active(tray_active, cx);
    }

    pub(crate) fn refresh_shell_badges(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.desktop_shell_port.clone() else {
            return;
        };
        let badges = self.server_runtime.shell_badges();
        let tray_active = self.desktop_shell_coordinator.on_badges_changed(
            self.desktop.settings(),
            &badges,
            port.as_ref(),
        );
        self.set_tray_active(tray_active, cx);
    }

    pub(crate) fn handle_system_appearance_changed(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.desktop_shell_port.clone() else {
            return;
        };
        let is_dark = port.is_system_dark_mode();
        let tray_active = self.desktop_shell_coordinator.on_system_theme_changed(
            self.desktop.settings(),
            is_dark,
            port.as_ref(),
        );
        self.set_tray_active(tray_active, cx);
    }

    fn apply_tray_settings_change(
        &mut self,
        update: impl FnOnce(
            &mut desktop_settings::DesktopSettingsModalState,
            &mut desktop::DesktopLifecycle,
        ) -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !update(&mut self.desktop_settings_modal, &mut self.desktop) {
            cx.notify();
            return self.close_lifecycle.tray_active();
        }
        let tray_active = if let Some(port) = self.desktop_shell_port.clone() {
            self.desktop_shell_coordinator
                .on_settings_changed(self.desktop.settings(), port.as_ref())
        } else {
            self.close_lifecycle.tray_active()
        };
        self.set_tray_active(tray_active, cx);
        tray_active
    }

    /// Toggles `show_tray_icon` live without requiring a restart on macOS/Linux.
    /// Windows forces the **System Tray** enabled via `should_show_tray_icon`.
    /// Rolls back cleanly without mutating shell state if persistence fails.
    pub(crate) fn set_desktop_show_tray_icon(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.apply_tray_settings_change(
            |modal, desktop| modal.set_show_tray_icon(enabled, desktop),
            cx,
        )
    }

    /// Updates `tray_icon_theme` live without requiring a restart.
    /// Rolls back cleanly without mutating shell state if persistence fails.
    pub(crate) fn set_desktop_tray_icon_theme(
        &mut self,
        theme: desktop::TrayIconTheme,
        cx: &mut Context<Self>,
    ) -> bool {
        self.apply_tray_settings_change(
            |modal, desktop| modal.set_tray_icon_theme(theme, desktop),
            cx,
        )
    }

    /// Updates `show_unread_badge` live without requiring a restart.
    /// Rolls back cleanly without mutating shell state if persistence fails.
    pub(crate) fn set_desktop_show_unread_badge(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if !self
            .desktop_settings_modal
            .set_show_unread_badge(enabled, &mut self.desktop)
        {
            cx.notify();
            return;
        }
        if let Some(port) = self.desktop_shell_port.clone() {
            self.desktop_shell_coordinator
                .set_show_unread_badge(enabled, port.as_ref());
        }
        cx.notify();
    }

    pub(crate) fn quit_via_main_or_headless(weak_app: &WeakEntity<Self>, cx: &mut App) {
        let main_window = weak_app
            .read_with(cx, |app, _| app.main_window_handle)
            .ok()
            .flatten();
        let handled = if let Some(handle) = main_window {
            handle
                .update(cx, |_, window, cx| {
                    let _ = weak_app.update(cx, |app, cx| {
                        app.quit_immediately(Some(window), cx);
                    });
                })
                .is_ok()
        } else {
            false
        };
        if !handled {
            let _ = weak_app.update(cx, |app, cx| {
                app.quit_immediately(None, cx);
            });
        }
    }

    pub(crate) fn dispatch_tray_event(
        entity: Entity<Self>,
        event: desktop_shell::TrayEvent,
        cx: &mut App,
    ) {
        let close_dialog_open = entity.read(cx).close_lifecycle.dialog().is_some();
        match desktop_shell::resolve_tray_event(event, close_dialog_open) {
            desktop_shell::TrayAction::Ignore => {}
            desktop_shell::TrayAction::RestoreMainWindow => {
                Self::activate_or_reopen_with(entity, cx, |_, _, _| {});
            }
            desktop_shell::TrayAction::SwitchServer(server_id) => {
                Self::activate_or_reopen_with(entity, cx, move |app, window, cx| {
                    app.server_switcher.close();
                    app.switch_to_server(server_id, window, cx);
                });
            }
            desktop_shell::TrayAction::OpenSettings => {
                Self::activate_or_reopen_with(entity, cx, |app, _window, cx| {
                    app.open_desktop_settings(cx);
                });
            }
            desktop_shell::TrayAction::Quit => {
                Self::quit_via_main_or_headless(&entity.downgrade(), cx);
            }
        }
    }

    pub(crate) fn activate_or_reopen_with<F>(entity: Entity<Self>, cx: &mut App, f: F)
    where
        F: FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let (action, existing_handle) = entity.read_with(cx, |app, _| {
            (
                app.shell_coordinator.on_activate_requested(),
                app.main_window_handle,
            )
        });
        let cb = std::rc::Rc::new(std::cell::RefCell::new(Some(
            Box::new(f) as AfterMainWindowOpen
        )));
        match action {
            shell_runtime::ActivateMainWindowAction::IgnoreQuitting => {}
            shell_runtime::ActivateMainWindowAction::ActivateExisting => {
                if let Some(handle) = existing_handle {
                    cx.activate(true);
                    let cb_existing = std::rc::Rc::clone(&cb);
                    let updated = handle.update(cx, |_, window, cx| {
                        #[cfg(target_os = "windows")]
                        desktop_shell::show_window_native(window);
                        window.activate_window();
                        if let Some(callback) = cb_existing.borrow_mut().take() {
                            let _ = entity.update(cx, |app, cx| callback(app, window, cx));
                        }
                    });
                    if updated.is_ok() {
                        return;
                    }
                    let _ = entity.update(cx, |app, cx| {
                        app.detach_main_window(handle.window_id(), cx);
                    });
                }
                Self::open_main_window_for_app(entity, cx, cb.borrow_mut().take());
            }
            shell_runtime::ActivateMainWindowAction::RecreateAndAttach => {
                Self::open_main_window_for_app(entity, cx, cb.borrow_mut().take());
            }
        }
    }

    fn open_main_window_for_app(
        app_entity: Entity<Self>,
        cx: &mut App,
        after_open: Option<AfterMainWindowOpen>,
    ) {
        let (decorations, saved, restore_mode) = app_entity.read_with(cx, |app, _| {
            (
                app.desktop.window_decorations(),
                app.bounds_tracker.to_saved_bounds(),
                app.bounds_tracker.restore_mode(),
            )
        });
        let initial_rect = Bounds::new(
            point(px(saved.x as f32), px(saved.y as f32)),
            size(px(saved.width as f32), px(saved.height as f32)),
        );
        let initial_window_bounds = window_bounds_for_mode(initial_rect, restore_mode);
        let app_for_build = app_entity.clone();
        open_window(
            WindowOptions {
                window_bounds: Some(initial_window_bounds),
                window_min_size: Some(size(
                    px(window_bounds::MIN_WINDOW_WIDTH as f32),
                    px(window_bounds::MIN_WINDOW_HEIGHT as f32),
                )),
                app_id: Some(single_instance::APP_ID.to_string()),
                icon: icons::window_icon(),
                window_decorations: decorations,
                ..TitleBar::window_options()
            },
            cx,
            move |window, cx| {
                let handle = window.window_handle();
                if cfg!(not(target_os = "windows")) {
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, _| {
                            apply_post_open_window_mode(window, restore_mode);
                        });
                    });
                }
                let _ = app_for_build.update(cx, |app, cx| {
                    app.attach_main_window(window, cx);
                    if let Some(callback) = after_open {
                        callback(app, window, cx);
                    }
                });
                window.activate_window();
                cx.activate(true);
                app_for_build
            },
        )
        .detach_and_log_err(cx);
    }

    fn server_session(&self) -> Option<mattermost::ServerSession> {
        self.active_session.clone()
    }

    pub(crate) fn server_session_for(
        &self,
        server_id: &servers::ServerId,
    ) -> Option<mattermost::ServerSession> {
        if self.server_runtime.active_server_id().as_ref() == Some(server_id)
            && self.active_session.is_some()
        {
            return self.active_session.clone();
        }
        let session = self.server_runtime.session_for_server(server_id)?;
        self.http_client.session(session).ok()
    }

    pub(crate) fn avatar_image_for_server(
        &self,
        server_id: &servers::ServerId,
        user_id: &str,
    ) -> Option<Arc<gpui_kit::Image>> {
        match self
            .workspace_caches
            .get(server_id)
            .and_then(|c| c.avatars.get(user_id))
        {
            Some(AvatarState::Ready(img)) => Some(img.clone()),
            _ => None,
        }
    }

    pub(crate) fn find_post_in_server(
        &self,
        server_id: &servers::ServerId,
        post_id: &str,
    ) -> Option<mattermost::Post> {
        let cache = self.workspace_caches.get(server_id)?;
        if let Some(thread) = cache.active_thread.as_ref()
            && let Some(post) = thread.posts_by_id.get(post_id)
        {
            return Some(post.clone());
        }
        for ch_cache in cache.chat_caches.values() {
            if let Some(post) = ch_cache.posts_by_id.get(post_id) {
                return Some(post.clone());
            }
        }
        None
    }

    fn popout_now_ms(&self) -> u64 {
        self.popout_epoch.elapsed().as_millis() as u64
    }

    pub(crate) fn save_shared_draft(
        &mut self,
        server_id: &servers::ServerId,
        key: String,
        draft: composer::ComposerDraft,
        cx: &mut Context<Self>,
    ) {
        self.server_runtime
            .save_draft(server_id, key.clone(), draft.clone());
        if self.server_runtime.active_server_id().as_ref() == Some(server_id) {
            self.composer_drafts.insert(key.clone(), draft.clone());
            let sync_channel = self.channel_composer_key.as_deref() == Some(key.as_str());
            let sync_thread = self.thread_composer_key.as_deref() == Some(key.as_str());
            if sync_channel || sync_thread {
                let main_ent = cx.entity().clone();
                let next_text = draft.text.clone();
                cx.defer(move |cx| {
                    let Some(main_win) = main_ent.read(cx).main_window_handle else {
                        return;
                    };
                    let _ = main_win.update(cx, |_, window, cx| {
                        let _ = main_ent.update(cx, |app, cx| {
                            let Some(views) = app.main_views.as_ref() else {
                                return;
                            };
                            if sync_channel {
                                let cur = views.channel_composer.input.read(cx).value().to_string();
                                if cur != next_text {
                                    views.channel_composer.input.update(cx, |state, cx| {
                                        state.set_value(next_text.clone(), window, cx);
                                    });
                                }
                            }
                            if sync_thread {
                                let cur = views.thread_composer.input.read(cx).value().to_string();
                                if cur != next_text {
                                    views.thread_composer.input.update(cx, |state, cx| {
                                        state.set_value(next_text, window, cx);
                                    });
                                }
                            }
                        });
                    });
                });
            }
        }
    }

    pub(crate) fn remove_shared_draft(
        &mut self,
        server_id: &servers::ServerId,
        key: &str,
        cx: &mut Context<Self>,
    ) {
        self.server_runtime.remove_draft(server_id, key);
        if self.server_runtime.active_server_id().as_ref() == Some(server_id) {
            self.composer_drafts.remove(key);
            let clear_channel = self.channel_composer_key.as_deref() == Some(key);
            let clear_thread = self.thread_composer_key.as_deref() == Some(key);
            if clear_channel || clear_thread {
                let main_ent = cx.entity().clone();
                cx.defer(move |cx| {
                    let Some(main_win) = main_ent.read(cx).main_window_handle else {
                        return;
                    };
                    let _ = main_win.update(cx, |_, window, cx| {
                        let _ = main_ent.update(cx, |app, cx| {
                            let Some(views) = app.main_views.as_mut() else {
                                return;
                            };
                            if clear_channel {
                                views.channel_composer.clear_after_send(window, cx);
                            }
                            if clear_thread {
                                views.thread_composer.clear_after_send(window, cx);
                            }
                        });
                    });
                });
            }
        }
    }

    fn channel_title_and_kind(
        &self,
        server_id: &servers::ServerId,
        channel_id: &str,
    ) -> (
        Option<String>,
        bool,
        Option<String>,
        Option<String>,
        Option<String>,
    ) {
        let ch = self
            .workspace_caches
            .get(server_id)
            .and_then(|c| c.channels_by_id.get(channel_id))
            .or_else(|| {
                if self.server_runtime.active_server_id().as_ref() == Some(server_id) {
                    self.resolve_channel(channel_id)
                } else {
                    None
                }
            });
        let Some(ch) = ch else {
            return (None, false, None, None, None);
        };
        let is_dm_or_gm = ch.channel_type == "D" || ch.channel_type == "G";
        let display_name = if !ch.display_name.trim().is_empty() {
            Some(ch.display_name.clone())
        } else if !ch.name.trim().is_empty() {
            Some(ch.name.clone())
        } else {
            None
        };
        let dm_username = if ch.channel_type == "D" {
            self.server_runtime
                .session_for_server(server_id)
                .and_then(|s| mattermost::get_user_id_from_channel_name(&s.user.id, &ch.name))
                .and_then(|other_id| {
                    self.workspace_caches
                        .get(server_id)
                        .and_then(|c| c.users_by_id.get(&other_id))
                        .map(|u| u.username.clone())
                })
        } else {
            None
        };
        (
            display_name,
            is_dm_or_gm,
            Some(ch.name.clone()),
            Some(ch.channel_type.clone()),
            dm_username,
        )
    }

    fn team_display_and_slug(&self, team_id: Option<&str>) -> (Option<String>, Option<String>) {
        let Some(tid) = team_id else {
            return (None, None);
        };
        let team = self.teams.iter().find(|t| t.id == tid);
        match team {
            Some(t) => {
                let display = if !t.display_name.trim().is_empty() {
                    Some(t.display_name.clone())
                } else {
                    Some(t.name.clone())
                };
                (display, Some(t.name.clone()))
            }
            None => (None, None),
        }
    }

    fn team_display_and_slug_for_server(
        &self,
        server_id: &servers::ServerId,
        team_id: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        let Some(tid) = team_id else {
            return (None, None);
        };
        let cached = self
            .workspace_caches
            .get(server_id)
            .and_then(|c| c.teams.iter().find(|t| t.id == tid));
        let team = cached.or_else(|| {
            if self.server_runtime.active_server_id().as_ref() == Some(server_id) {
                self.teams.iter().find(|t| t.id == tid)
            } else {
                None
            }
        });
        match team {
            Some(t) => {
                let display = if !t.display_name.trim().is_empty() {
                    Some(t.display_name.clone())
                } else {
                    Some(t.name.clone())
                };
                (display, Some(t.name.clone()))
            }
            None => (None, None),
        }
    }

    pub(crate) fn pop_out_active_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel_id) = self.selected_channel_id.clone() else {
            return;
        };
        self.open_channel_in_new_window(channel_id, window, cx);
    }

    pub(crate) fn open_channel_in_new_window(
        &mut self,
        channel_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let team_id = self
            .resolve_channel(&channel_id)
            .map(|c| c.team_id.clone())
            .filter(|t| !t.is_empty())
            .or_else(|| self.active_team_id.clone());
        let (channel_name, is_dm_or_gm, _, _, _) =
            self.channel_title_and_kind(&server_id, &channel_id);
        let (team_name, _) = self.team_display_and_slug(team_id.as_deref());

        self.flush_composer_drafts_to_runtime(window, cx);
        let target = servers::PopoutTarget::Channel {
            team_id,
            channel_id,
        };
        let now_ms = self.popout_now_ms();
        match self.server_runtime.open_popout(
            &server_id,
            target,
            channel_name,
            team_name,
            is_dm_or_gm,
            now_ms,
        ) {
            Ok((_view_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn move_tab_to_new_window(
        &mut self,
        view_id: servers::ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        let tab_snap = self
            .server_runtime
            .tab_bar_snapshot(&server_id)
            .and_then(|snap| snap.tabs.into_iter().find(|t| t.id == view_id));
        let is_active_tab = tab_snap.as_ref().is_some_and(|t| t.is_active);
        let resolved_channel_id = if is_active_tab {
            leaving
                .channel_id
                .clone()
                .or_else(|| tab_snap.as_ref().and_then(|t| t.channel_id.clone()))
        } else {
            tab_snap.as_ref().and_then(|t| t.channel_id.clone())
        };
        let resolved_team_id = if is_active_tab {
            leaving
                .team_id
                .clone()
                .or_else(|| tab_snap.as_ref().and_then(|t| t.team_id.clone()))
        } else {
            tab_snap.as_ref().and_then(|t| t.team_id.clone())
        };
        let (channel_name, is_dm_or_gm, _, _, _) = match resolved_channel_id.as_deref() {
            Some(ch_id) => self.channel_title_and_kind(&server_id, ch_id),
            None => (None, false, None, None, None),
        };
        let (team_name, _) = self.team_display_and_slug(resolved_team_id.as_deref());
        let now_ms = self.popout_now_ms();
        match self.server_runtime.move_tab_to_new_window(
            &server_id,
            &view_id,
            Some(leaving),
            channel_name,
            team_name,
            is_dm_or_gm,
            now_ms,
        ) {
            Ok((_popout_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn merge_channel_posts_for_server(
        &mut self,
        server_id: &servers::ServerId,
        channel_id: &str,
        posts: HashMap<String, mattermost::Post>,
        order: Vec<String>,
        users: HashMap<String, MattermostUser>,
        stats: Option<mattermost::ChannelStats>,
        cx: &mut Context<Self>,
    ) {
        let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
        server_cache.users_by_id.extend(users);
        let cache = server_cache
            .chat_caches
            .entry(channel_id.to_string())
            .or_default();
        cache.is_loading = false;
        cache.error = None;
        cache.has_loaded_once = true;
        if let Some(s) = stats {
            cache.stats = Some(s);
        }
        cache.posts_by_id.extend(posts);
        let mut ids: Vec<String> = order
            .into_iter()
            .filter(|id| cache.posts_by_id.contains_key(id))
            .collect();
        ids.reverse();
        for id in cache.posts_by_id.keys() {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids.sort_by_key(|id| cache.posts_by_id.get(id).map(|p| p.create_at).unwrap_or(0));
        cache.chronological_ids = ids;
        if self.server_runtime.active_server_id().as_ref() == Some(server_id)
            && self.selected_channel_id.as_deref() == Some(channel_id)
        {
            self.rebuild_active_timeline(true, cx);
        }
        cx.notify();
    }

    pub(crate) fn handle_popout_link_click(
        &mut self,
        server_id: &servers::ServerId,
        raw_url: &str,
        open_mode: links::LinkOpenMode,
        cx: &mut Context<Self>,
    ) {
        let Some(server_url) = self
            .server_runtime
            .server_by_id(server_id)
            .map(|e| e.url.clone())
        else {
            return;
        };
        match links::classify_link(raw_url, &server_url) {
            links::LinkClassification::InternalRoute { route, .. } => {
                let main_ent = cx.entity().clone();
                let target_sid = server_id.clone();
                cx.defer(move |cx| {
                    Self::activate_or_reopen_with(main_ent, cx, move |app, window, cx| {
                        if app.server_runtime.active_server_id().as_ref() != Some(&target_sid) {
                            let leaving =
                                app.session.as_ref().map(|_| servers::ActiveSessionContext {
                                    crt_enabled: app.display_settings().collapsed_reply_threads,
                                    own_status: app.own_status.clone(),
                                    navigation: servers::ServerNavigationState {
                                        active_team_id: app.active_team_id.clone(),
                                        selected_channel_id: app.selected_channel_id.clone(),
                                        active_thread_root_id: app.active_thread_root_id(),
                                        composer_drafts: app.composer_drafts.clone(),
                                    },
                                });
                            if let Ok(fx) = app.server_runtime.switch_to(&target_sid, leaving) {
                                app.apply_runtime_effects(fx, Some(window), cx);
                            }
                        }
                        app.navigate_to_same_server_route(route, open_mode, window, cx);
                    });
                });
            }
            links::LinkClassification::InternalOther { url }
            | links::LinkClassification::External { url } => {
                cx.open_url(&url);
            }
            links::LinkClassification::Ignored => {}
        }
    }

    pub(crate) fn pop_out_active_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let Some(thread) = self.active_cache().and_then(|c| c.active_thread.as_ref()) else {
            return;
        };
        let channel_id = thread.channel_id.clone();
        let root_post_id = thread.root_post_id.clone();
        let team_id = self
            .resolve_channel(&channel_id)
            .map(|c| c.team_id.clone())
            .filter(|t| !t.is_empty())
            .or_else(|| self.active_team_id.clone());
        let (channel_name, is_dm_or_gm, _, _, _) =
            self.channel_title_and_kind(&server_id, &channel_id);
        let (team_name, _) = self.team_display_and_slug(team_id.as_deref());

        self.flush_composer_drafts_to_runtime(window, cx);
        let target = servers::PopoutTarget::Thread {
            team_id,
            channel_id,
            root_post_id,
        };
        let now_ms = self.popout_now_ms();
        match self.server_runtime.open_popout(
            &server_id,
            target,
            channel_name,
            team_name,
            is_dm_or_gm,
            now_ms,
        ) {
            Ok((_view_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn pop_out_active_rhs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let team_id = self.active_team_id.clone();
        let target = match self.search.mode {
            search::RhsMode::RecentMentions => servers::PopoutTarget::RecentMentions {
                team_id: team_id.clone(),
                is_cross_team: true,
            },
            search::RhsMode::SavedMessages => servers::PopoutTarget::SavedMessages {
                team_id: team_id.clone(),
                is_cross_team: true,
            },
            search::RhsMode::SearchResults => {
                let query = self
                    .search
                    .last_submitted_query
                    .clone()
                    .unwrap_or_else(|| self.search.query.clone());
                servers::PopoutTarget::Search {
                    team_id: team_id.clone(),
                    query,
                    search_team_id: team_id.clone(),
                    is_cross_team: false,
                }
            }
            search::RhsMode::Thread => {
                self.pop_out_active_thread(window, cx);
                return;
            }
            search::RhsMode::Closed => return,
        };
        let (team_name, _) = self.team_display_and_slug(team_id.as_deref());
        let now_ms = self.popout_now_ms();
        match self
            .server_runtime
            .open_popout(&server_id, target, None, team_name, false, now_ms)
        {
            Ok((_view_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn handle_popout_focused(
        &mut self,
        view_id: &servers::ViewId,
        cx: &mut Context<Self>,
    ) {
        let fx = self.server_runtime.on_popout_focused(view_id);
        self.apply_runtime_effects(fx, None, cx);
    }

    pub(crate) fn handle_popout_window_closed(
        &mut self,
        view_id: &servers::ViewId,
        cx: &mut Context<Self>,
    ) {
        self.popout_handles.remove(view_id);
        if self.closing_all_popouts {
            return;
        }
        let fx = self.server_runtime.close_popout(view_id);
        self.apply_runtime_effects(fx, None, cx);
    }

    pub(crate) fn dock_popout_to_main(
        &mut self,
        view_id: &servers::ViewId,
        cx: &mut Context<Self>,
    ) {
        self.popout_handles.remove(view_id);
        let vid = view_id.clone();
        let main_ent = cx.entity().clone();
        cx.defer(move |cx| {
            Self::activate_or_reopen_with(main_ent, cx, move |app, window, cx| {
                let leaving = app.session.as_ref().map(|_| servers::ActiveSessionContext {
                    crt_enabled: app.display_settings().collapsed_reply_threads,
                    own_status: app.own_status.clone(),
                    navigation: servers::ServerNavigationState {
                        active_team_id: app.active_team_id.clone(),
                        selected_channel_id: app.selected_channel_id.clone(),
                        active_thread_root_id: app.active_thread_root_id(),
                        composer_drafts: app.composer_drafts.clone(),
                    },
                });
                match app.server_runtime.dock_popout_to_main_window(&vid, leaving) {
                    Ok(fx) => {
                        app.apply_runtime_effects(fx, Some(window), cx);
                    }
                    Err(err) => {
                        app.show_toast(err.to_string(), true, cx);
                    }
                }
            });
        });
    }

    pub(crate) fn can_copy_popout_link(&self, view_id: &servers::ViewId) -> bool {
        let Some(snap) = self.server_runtime.popout_snapshot(view_id) else {
            return false;
        };
        let Some(entry) = self.server_runtime.server_by_id(&snap.server_id) else {
            return false;
        };
        let (_, team_slug) =
            self.team_display_and_slug_for_server(&snap.server_id, snap.target.team_id());
        let (_, _, ch_slug, ch_type, dm_user) = match snap.target.channel_id() {
            Some(ch_id) => self.channel_title_and_kind(&snap.server_id, ch_id),
            None => (None, false, None, None, None),
        };
        let link = servers::format_popout_link(
            &entry.url,
            &snap.target,
            team_slug.as_deref(),
            ch_slug.as_deref(),
            ch_type.as_deref(),
            dm_user.as_deref(),
        );
        servers::is_safe_browser_url(&link)
    }

    pub(crate) fn copy_popout_link(&mut self, view_id: &servers::ViewId, cx: &mut Context<Self>) {
        let Some(snap) = self.server_runtime.popout_snapshot(view_id) else {
            return;
        };
        let Some(entry) = self.server_runtime.server_by_id(&snap.server_id) else {
            return;
        };
        let (_, team_slug) =
            self.team_display_and_slug_for_server(&snap.server_id, snap.target.team_id());
        let (_, _, ch_slug, ch_type, dm_user) = match snap.target.channel_id() {
            Some(ch_id) => self.channel_title_and_kind(&snap.server_id, ch_id),
            None => (None, false, None, None, None),
        };
        let link = servers::format_popout_link(
            &entry.url,
            &snap.target,
            team_slug.as_deref(),
            ch_slug.as_deref(),
            ch_type.as_deref(),
            dm_user.as_deref(),
        );
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.show_toast("Link copied to clipboard", false, cx);
    }

    pub(crate) fn focus_reply_post_in_main(
        &mut self,
        view_id: &servers::ViewId,
        post_id: String,
        channel_id: Option<String>,
        root_post_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match self.server_runtime.focus_reply_post_from_popout(
            view_id,
            post_id,
            channel_id,
            root_post_id,
        ) {
            Ok(fx) => {
                self.apply_runtime_effects(fx, None, cx);
                self.activate_main_window(cx);
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    fn handle_deep_link(
        &mut self,
        _url: &str,
        _window: Option<&mut Window>,
        _cx: &mut Context<Self>,
    ) {
        // Section 3.12 will wire full mattermost:// navigation into the primary tab.
        #[cfg(debug_assertions)]
        eprintln!("Debug: received deep link (navigation pending Section 3.12)");
    }

    pub(crate) fn refresh_app_menus(&self, cx: &mut Context<Self>) {
        let state = app_menu::AppMenuState::from_runtime(&self.server_runtime);
        app_menu::install_app_menus(&state, app_menu::MenuPlatform::current(), cx);
        if let Some(views) = self.main_views.as_ref() {
            views.app_menu_bar.update(cx, |bar, cx| bar.reload(cx));
        }
    }

    fn title_bar_menu_mode(&self, window: &Window) -> app_menu::TitleBarMenuMode {
        let use_server_decorations = matches!(window.window_decorations(), Decorations::Server);
        app_menu::TitleBarMenuMode::for_window(
            app_menu::MenuPlatform::current(),
            use_server_decorations,
        )
    }

    fn open_main_app_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = app_menu::AppMenuState::from_runtime(&self.server_runtime);
        let menu = app_menu::build_app_popup_menu(&state, app_menu::MenuPlatform::current());
        let left_count = icons::window_control_count(icons::WindowControlSide::Left, window, cx);
        let origin = point(
            TITLE_BAR_HEIGHT * left_count as f32 + px(2.),
            TITLE_BAR_HEIGHT,
        );
        gpui_kit::component::native_menu::NativeMenu::from(menu).show(origin, window, cx);
    }

    fn activate_main_window(&self, cx: &mut Context<Self>) {
        let main_ent = cx.entity().clone();
        cx.defer(move |cx| {
            Self::activate_or_reopen_with(main_ent, cx, |_, _, _| {});
        });
    }

    pub(crate) fn apply_zoom_shortcut(
        &mut self,
        shortcut: zoom::ZoomShortcut,
        active_window: Option<&mut Window>,
        active_handle: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        if !self.desktop.apply_zoom_shortcut(shortcut) {
            return;
        }
        if let Err(err) = self.desktop.save_settings() {
            eprintln!("Warning: failed to persist zoom setting: {err}");
        }
        self.sync_zoom_to_all_windows(active_window, active_handle, cx);
    }

    fn sync_zoom_to_all_windows(
        &self,
        active_window: Option<&mut Window>,
        active_handle: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let rem_size = px(self.desktop.rem_size_px());
        if let Some(window) = active_window {
            window.set_rem_size(rem_size);
            window.refresh();
        }
        let other_handles: Vec<AnyWindowHandle> = self
            .main_window_handle
            .into_iter()
            .chain(self.popout_handles.values().map(|(h, _)| *h))
            .filter(|h| *h != active_handle)
            .collect();
        if !other_handles.is_empty() {
            cx.defer(move |cx| {
                for handle in other_handles {
                    let _ = handle.update(cx, |_, window, _| {
                        window.set_rem_size(rem_size);
                        window.refresh();
                    });
                }
            });
        }
        cx.notify();
    }

    fn record_window_bounds_and_schedule_save(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.desktop.bounds_info_path().is_none() {
            return;
        }
        let snap = snapshot_window_bounds(window);
        if !self.bounds_tracker.observe(snap) {
            return;
        }
        let token = self.bounds_tracker.schedule_debounce();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(window_bounds::BOUNDS_SAVE_DEBOUNCE)
                .await;
            let _ = this.update(cx, |app, _cx| {
                if let Some(path) = app.desktop.bounds_info_path()
                    && let Err(err) = app.bounds_tracker.flush_token_to_path(&path, token)
                {
                    eprintln!("Warning: failed to save window bounds: {err}");
                }
            });
        })
        .detach();
    }

    fn record_and_flush_window_bounds(&mut self, window: Option<&Window>) {
        let Some(path) = self.desktop.bounds_info_path() else {
            return;
        };
        if let Some(window) = window {
            self.bounds_tracker.observe(snapshot_window_bounds(window));
        }
        if let Err(err) = self.bounds_tracker.flush_to_path(&path) {
            eprintln!("Warning: failed to save window bounds: {err}");
        }
    }

    fn is_on_last_tab(&self) -> bool {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return true;
        };
        self.server_runtime
            .tab_bar_snapshot(&server_id)
            .is_none_or(|snap| snap.tabs.len() <= 1)
    }

    pub(crate) fn quit_immediately(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        if self.closing_all_popouts {
            return;
        }
        let open_popouts: Vec<servers::ViewId> = self.popout_handles.keys().cloned().collect();
        let _ = self.shell_coordinator.begin_explicit_quit(open_popouts);
        self.close_lifecycle.mark_will_quit();
        self.record_and_flush_window_bounds(window);
        self.close_all_popouts_and_quit(cx);
    }

    fn hide_main_window_to_tray(
        &mut self,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(window) = window {
            self.flush_composer_drafts_to_runtime(window, cx);
        }
        self.record_and_flush_window_bounds(window);
        #[cfg(target_os = "macos")]
        {
            cx.hide();
            false
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(window) = window {
                desktop_shell::hide_window_native(window);
            }
            false
        }
        #[cfg(target_os = "linux")]
        {
            // On Linux (`ADR-0007`), hide-to-tray destroys the Main Window while keeping
            // headless LoginApp, WebSockets, notifications, tray, and Popout Windows live.
            true
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            cx.hide();
            false
        }
    }

    /// Routes a **Main Window** close request through [`close_lifecycle::CloseLifecycleState`].
    ///
    /// Returns `true` when the caller should allow the native window to close now.
    fn request_main_window_close(
        &mut self,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(action) = self.close_lifecycle.request_close(
            close_lifecycle::ClosePlatform::current(),
            self.desktop.settings(),
        ) else {
            return false;
        };
        match action {
            close_lifecycle::CloseAction::QuitImmediately => {
                self.quit_immediately(window, cx);
                true
            }
            close_lifecycle::CloseAction::HideToDock => {
                if let Some(window) = window {
                    self.flush_composer_drafts_to_runtime(window, cx);
                }
                self.record_and_flush_window_bounds(window);
                cx.hide();
                false
            }
            close_lifecycle::CloseAction::HideToTray => self.hide_main_window_to_tray(window, cx),
            close_lifecycle::CloseAction::ShowMinimizeToTrayDialog
            | close_lifecycle::CloseAction::ShowCloseConfirmDialog => {
                cx.notify();
                false
            }
        }
    }

    pub(crate) fn set_close_dialog_checkbox(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.close_lifecycle.set_dialog_checkbox(checked);
        cx.notify();
    }

    pub(crate) fn cancel_close_dialog(&mut self, cx: &mut Context<Self>) {
        self.close_lifecycle.cancel_close();
        cx.notify();
    }

    pub(crate) fn confirm_close_dialog(&mut self, window: &Window, cx: &mut Context<Self>) {
        let dont_ask_again = self
            .close_lifecycle
            .dialog()
            .is_some_and(close_lifecycle::CloseDialogState::checkbox_checked);
        let mut next = self.desktop.settings().clone();
        let (_action, persist) = self
            .close_lifecycle
            .confirm_close(dont_ask_again, &mut next);
        if persist {
            self.desktop.update_settings(next);
            if let Err(err) = self.desktop.save_settings() {
                eprintln!("Warning: failed to save desktop settings: {err}");
            }
        }
        self.quit_immediately(Some(window), cx);
    }

    pub(crate) fn confirm_minimize_to_tray_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dont_show_again = self
            .close_lifecycle
            .dialog()
            .is_some_and(close_lifecycle::CloseDialogState::checkbox_checked);
        let mut next = self.desktop.settings().clone();
        let (_action, persist) = self
            .close_lifecycle
            .confirm_minimize_to_tray(dont_show_again, &mut next);
        if persist {
            self.desktop.update_settings(next);
            if let Err(err) = self.desktop.save_settings() {
                eprintln!("Warning: failed to save desktop settings: {err}");
            }
        }
        if self.hide_main_window_to_tray(Some(window), cx) {
            window.remove_window();
        }
        cx.notify();
    }

    fn close_all_popouts_and_quit(&mut self, cx: &mut Context<Self>) {
        if self.closing_all_popouts {
            return;
        }
        self.closing_all_popouts = true;
        let handles: Vec<AnyWindowHandle> =
            self.popout_handles.drain().map(|(_, (h, _))| h).collect();
        let _ = self.server_runtime.close_all_popouts();
        for handle in handles {
            let _ = handle.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
        cx.quit();
    }

    fn apply_popout_effects(
        &mut self,
        popout_effects: Vec<servers::PopoutEffect>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let main_rect = window
            .map(|w| {
                let b = w.bounds();
                servers::WindowRect {
                    x: f32::from(b.origin.x),
                    y: f32::from(b.origin.y),
                    width: f32::from(b.size.width),
                    height: f32::from(b.size.height),
                }
            })
            .unwrap_or(servers::WindowRect {
                x: 80.0,
                y: 80.0,
                width: DEFAULT_WINDOW_WIDTH,
                height: DEFAULT_WINDOW_HEIGHT,
            });

        for effect in popout_effects {
            match effect {
                servers::PopoutEffect::Open {
                    view_id,
                    server_id,
                    target,
                    title,
                    is_rhs,
                } => {
                    let rect = if is_rhs {
                        servers::rhs_popout_bounds(main_rect, f32::from(TITLE_BAR_HEIGHT))
                    } else {
                        servers::channel_popout_bounds(main_rect)
                    };
                    let bounds = Bounds::new(
                        point(px(rect.x), px(rect.y)),
                        size(px(rect.width), px(rect.height)),
                    );
                    let main_app = cx.entity();
                    let vid = view_id.clone();
                    let sid = server_id.clone();
                    let tgt = target.clone();
                    let ttl = title.clone();
                    let task = open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            window_min_size: Some(size(
                                px(servers::MIN_POPOUT_WIDTH),
                                px(servers::MIN_POPOUT_HEIGHT),
                            )),
                            app_id: Some(single_instance::APP_ID.to_string()),
                            icon: icons::window_icon(),
                            window_decorations: self.desktop.window_decorations(),
                            ..TitleBar::window_options()
                        },
                        cx,
                        move |window, cx| {
                            cx.new(|cx| {
                                popout::PopoutWindowApp::new(
                                    main_app, vid, sid, tgt, ttl, window, cx,
                                )
                            })
                        },
                    );
                    let main_weak = cx.entity().downgrade();
                    cx.spawn(async move |_, cx| {
                        if let Ok((handle, entity)) = task.await {
                            let _ = main_weak.update(cx, |app, _cx| {
                                app.popout_handles.insert(view_id, (handle, entity));
                            });
                        }
                    })
                    .detach();
                }
                servers::PopoutEffect::Focus { view_id, .. } => {
                    if let Some((handle, _)) = self.popout_handles.get(&view_id) {
                        let handle = *handle;
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, _| {
                                window.activate_window();
                            });
                        });
                    }
                }
                servers::PopoutEffect::Close { view_id, .. } => {
                    if let Some((handle, _)) = self.popout_handles.remove(&view_id) {
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, _| {
                                window.remove_window();
                            });
                        });
                    }
                }
                servers::PopoutEffect::UpdateTitle { view_id, title } => {
                    if let Some((handle, entity)) = self.popout_handles.get(&view_id).cloned() {
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| {
                                let _ = entity.update(cx, |p, cx| {
                                    p.set_title(title, Some(window), cx);
                                });
                            });
                        });
                    }
                }
                servers::PopoutEffect::MarkRead {
                    server_id,
                    channel_id,
                    thread_root_id,
                } => {
                    let is_active =
                        self.server_runtime.active_server_id().as_ref() == Some(&server_id);
                    if let Some(root_id) = thread_root_id {
                        // Focus on a Thread Popout marks the thread read without wiping
                        // unrelated channel-level unreads.
                        let team_id = self
                            .workspace_caches
                            .get(&server_id)
                            .and_then(|c| c.channels_by_id.get(&channel_id))
                            .map(|ch| ch.team_id.clone())
                            .filter(|t| !t.is_empty())
                            .or_else(|| is_active.then(|| self.active_team_id.clone()).flatten());
                        if let Some(team_id) = team_id
                            && let Some(mm) = self.server_session_for(&server_id)
                        {
                            let now_ms = jiff::Timestamp::now().as_millisecond();
                            cx.background_executor()
                                .spawn(async move {
                                    let _ = mm.posts().mark_thread_read(&team_id, &root_id, now_ms);
                                })
                                .detach();
                        }
                        if is_active {
                            cx.notify();
                        }
                    } else {
                        let tab_changed = self.server_runtime.update_channel_unreads_for_tabs(
                            &server_id,
                            &channel_id,
                            false,
                            0,
                        );
                        if is_active && let Some(data) = self.sidebar_data.as_mut() {
                            mattermost::mark_channels_read_optimistically(
                                data,
                                std::slice::from_ref(&channel_id),
                            );
                            self.sync_tab_unreads_from_sidebar();
                            cx.notify();
                        } else if tab_changed {
                            cx.notify();
                        }
                        if let Some(mm) = self.server_session_for(&server_id) {
                            cx.background_executor()
                                .spawn(async move {
                                    let _ = mm.channels().mark_viewed(&channel_id, None);
                                })
                                .detach();
                        }
                    }
                }
                servers::PopoutEffect::FocusReplyPost {
                    server_id,
                    team_id,
                    channel_id,
                    post_id,
                    root_post_id,
                } => {
                    let resolved_team_id = channel_id
                        .as_deref()
                        .and_then(|cid| {
                            self.workspace_caches
                                .get(&server_id)
                                .and_then(|c| c.channels_by_id.get(cid))
                                .map(|ch| ch.team_id.clone())
                                .filter(|t| !t.is_empty())
                        })
                        .or(team_id);
                    self.pending_focus_post_id = Some(post_id.clone());
                    let target = servers::NavigationTarget {
                        server_id,
                        team_id: resolved_team_id,
                        channel_id,
                        root_post_id,
                    };
                    let leaving = self
                        .session
                        .as_ref()
                        .map(|_| servers::ActiveSessionContext {
                            crt_enabled: self.display_settings().collapsed_reply_threads,
                            own_status: self.own_status.clone(),
                            navigation: servers::ServerNavigationState {
                                active_team_id: self.active_team_id.clone(),
                                selected_channel_id: self.selected_channel_id.clone(),
                                active_thread_root_id: self.active_thread_root_id(),
                                composer_drafts: self.composer_drafts.clone(),
                            },
                        });
                    if let Ok(fx) = self.server_runtime.navigate_to(target, leaving) {
                        self.apply_runtime_effects(fx, None, cx);
                    }
                    self.try_focus_pending_post_in_active_timeline(cx);
                    self.activate_main_window(cx);
                }
                servers::PopoutEffect::DockToMainWindow { server_id, target } => {
                    let active_matches =
                        self.server_runtime.active_server_id().as_ref() == Some(&server_id);
                    if !active_matches || self.session.is_none() || self.sidebar_loading {
                        self.pending_dock_rhs = Some((server_id, target));
                    } else {
                        self.apply_dock_target(target, cx);
                    }
                    cx.notify();
                }
            }
        }
    }

    fn apply_dock_target(&mut self, target: servers::PopoutTarget, cx: &mut Context<Self>) {
        match target {
            servers::PopoutTarget::Channel { channel_id, .. } => {
                self.select_channel(channel_id, cx);
            }
            servers::PopoutTarget::Thread {
                channel_id,
                root_post_id,
                ..
            } => {
                self.open_thread_in_channel(channel_id, root_post_id, None, cx);
            }
            servers::PopoutTarget::RecentMentions { .. } => {
                if self.search.mode != search::RhsMode::RecentMentions {
                    self.apply_rhs_transition(search::RhsAction::ToggleRecentMentions, None, cx);
                }
                self.fetch_recent_mentions(0, cx);
            }
            servers::PopoutTarget::SavedMessages { .. } => {
                if self.search.mode != search::RhsMode::SavedMessages {
                    self.apply_rhs_transition(search::RhsAction::ToggleSavedMessages, None, cx);
                }
                self.fetch_saved_messages(cx);
            }
            servers::PopoutTarget::Search { query, .. } => {
                self.search.query = query.clone();
                let main_ent = cx.entity().clone();
                cx.defer(move |cx| {
                    let Some(main_win) = main_ent.read(cx).main_window_handle else {
                        return;
                    };
                    let _ = main_win.update(cx, |_, window, cx| {
                        let _ = main_ent.update(cx, |app, cx| {
                            if let Some(views) = app.main_views.as_ref() {
                                views.search_input.update(cx, |state, cx| {
                                    state.set_value(query, window, cx);
                                });
                            }
                        });
                    });
                });
                self.submit_search(0, None, cx);
            }
        }
    }

    fn flush_pending_dock_rhs(&mut self, server_id: &servers::ServerId, cx: &mut Context<Self>) {
        if self
            .pending_dock_rhs
            .as_ref()
            .is_some_and(|(sid, _)| sid == server_id)
            && let Some((_, target)) = self.pending_dock_rhs.take()
        {
            self.apply_dock_target(target, cx);
        }
    }

    fn trigger_post_highlight(&mut self, post_id: String, cx: &mut Context<Self>) {
        self.highlight_seq = self.highlight_seq.wrapping_add(1);
        let seq = self.highlight_seq;
        self.highlighted_post_id = Some((post_id, seq));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app
                    .highlighted_post_id
                    .as_ref()
                    .is_some_and(|(_, active_seq)| *active_seq == seq)
                {
                    app.highlighted_post_id = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn try_focus_pending_post_in_active_timeline(&mut self, cx: &mut Context<Self>) {
        let Some(target_post_id) = self.pending_focus_post_id.clone() else {
            return;
        };
        let found_idx = self.active_cache().and_then(|c| {
            c.active_timeline
                .iter()
                .position(|r| r.post_id() == Some(target_post_id.as_str()))
        });
        if let Some(idx) = found_idx {
            self.pending_focus_post_id = None;
            self.message_scroller.update(cx, |s, cx| {
                s.scroll_to_item(idx, cx);
            });
            self.trigger_post_highlight(target_post_id, cx);
        }
    }

    pub(crate) fn active_cache(&self) -> Option<&ServerWorkspaceCache> {
        let id = self.server_runtime.active_server_id()?;
        self.workspace_caches.get(&id)
    }

    fn ensure_active_cache_mut(&mut self) -> Option<&mut ServerWorkspaceCache> {
        let id = self.server_runtime.active_server_id()?;
        Some(self.workspace_caches.entry(id).or_default())
    }

    fn evict_server_caches(&mut self, server_id: &servers::ServerId) {
        self.workspace_caches.remove(server_id);
    }

    fn known_active_user_ids(&self) -> HashSet<String> {
        self.active_cache()
            .map(|c| c.users_by_id.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn active_thread_root_id(&self) -> Option<String> {
        self.active_cache()
            .and_then(|c| c.active_thread.as_ref().map(|t| t.root_post_id.clone()))
    }

    pub(crate) fn apply_runtime_effects(
        &mut self,
        effects: servers::RuntimeEffects,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        for warning in effects.warnings {
            eprintln!("Warning: {warning}");
        }

        for ws_op in effects.ws {
            match ws_op {
                servers::WebSocketEffect::Connect {
                    server_id,
                    generation,
                    server_url,
                    token,
                } => {
                    self.connect_server_websocket(server_id, generation, server_url, token, cx);
                }
                servers::WebSocketEffect::Disconnect { server_id } => {
                    if let Some(mut handle) = self.ws_handles.remove(&server_id) {
                        handle.shutdown();
                    }
                }
            }
        }

        for server_id in effects.evict_caches {
            self.evict_server_caches(&server_id);
        }

        let mut other_popouts = Vec::new();
        let mut dock_popouts = Vec::new();
        for effect in effects.popouts {
            if matches!(effect, servers::PopoutEffect::DockToMainWindow { .. }) {
                dock_popouts.push(effect);
            } else {
                other_popouts.push(effect);
            }
        }
        if !other_popouts.is_empty() {
            self.apply_popout_effects(other_popouts, window.as_deref_mut(), cx);
        }

        if let Some(transition) = effects.workspace {
            match transition {
                servers::WorkspaceTransition::Activate {
                    server_id,
                    server_url,
                    session,
                    own_status,
                    restore_nav,
                } => {
                    let user_id = session.user.id.clone();
                    if let Some(w) = window.as_deref_mut()
                        && self.main_views.is_some()
                    {
                        self.reset_workspace_for_server_switch(w, cx);
                        if let Some(views) = self.main_views.as_ref() {
                            views.server_input.update(cx, |state, cx| {
                                state.set_value(server_url, w, cx);
                            });
                        }
                    }
                    self.workspace_caches.entry(server_id).or_default();
                    self.pending_server_nav = restore_nav;
                    if let Some(nav) = self.pending_server_nav.as_ref() {
                        self.composer_drafts = nav.composer_drafts.clone();
                    }
                    self.error_message = None;
                    self.login_notice = None;
                    self.is_restoring_session = false;
                    self.active_session = self.http_client.session(&session).ok();
                    self.session = Some(session);
                    self.own_status = own_status;
                    self.sidebar_loading = true;
                    self.sidebar_error = None;
                    self.ensure_avatar_loaded(&user_id, cx);
                    self.load_initial_workspace(cx);
                }
                servers::WorkspaceTransition::AwaitRestore {
                    server_url,
                    restore_nav,
                    ..
                } => {
                    self.active_session = None;
                    self.session = None;
                    self.pending_server_nav = restore_nav;
                    if let Some(w) = window.as_deref_mut()
                        && self.main_views.is_some()
                    {
                        self.reset_workspace_for_server_switch(w, cx);
                        if let Some(views) = self.main_views.as_ref() {
                            views.server_input.update(cx, |state, cx| {
                                state.set_value(server_url, w, cx);
                            });
                        }
                    }
                    if let Some(nav) = self.pending_server_nav.as_ref() {
                        self.composer_drafts = nav.composer_drafts.clone();
                    }
                    self.is_restoring_session = true;
                }
                servers::WorkspaceTransition::ShowSignIn {
                    server_url,
                    notice,
                    error,
                    ..
                } => {
                    self.active_session = None;
                    self.session = None;
                    self.pending_server_nav = None;
                    self.is_restoring_session = false;
                    if let Some(w) = window.as_deref_mut()
                        && self.main_views.is_some()
                    {
                        self.reset_workspace_for_server_switch(w, cx);
                        if let Some(views) = self.main_views.as_ref() {
                            views.server_input.update(cx, |state, cx| {
                                state.set_value(server_url, w, cx);
                            });
                            views.login_id_input.update(cx, |state, cx| {
                                state.set_value("", w, cx);
                                state.focus(w, cx);
                            });
                            views.password_input.update(cx, |state, cx| {
                                state.set_value("", w, cx);
                            });
                        }
                    }
                    self.login_notice = notice.map(Into::into);
                    self.error_message = error.map(Into::into);
                }
                servers::WorkspaceTransition::ShowOnboarding => {
                    self.active_session = None;
                    self.session = None;
                    self.pending_server_nav = None;
                    self.is_restoring_session = false;
                    if let Some(w) = window.as_deref_mut()
                        && self.main_views.is_some()
                    {
                        self.reset_workspace_for_server_switch(w, cx);
                        self.add_server_form.reset_fields();
                        self.add_server_syncing_name = true;
                        if let Some(views) = self.main_views.as_ref() {
                            views.add_server_url_input.update(cx, |state, cx| {
                                state.set_value("", w, cx);
                                state.focus(w, cx);
                            });
                            views.add_server_name_input.update(cx, |state, cx| {
                                state.set_value("", w, cx);
                            });
                        }
                        self.add_server_syncing_name = false;
                    }
                }
                servers::WorkspaceTransition::ReloadActive { clear_caches, .. } => {
                    if clear_caches {
                        self.clear_active_workspace_caches(cx);
                    }
                    self.load_initial_workspace(cx);
                }
                servers::WorkspaceTransition::NavigateActive {
                    team_id,
                    channel_id,
                    root_post_id,
                } => {
                    if self.session.is_some() {
                        if let Some(tid) = team_id
                            && self.active_team_id.as_deref() != Some(tid.as_str())
                        {
                            self.switch_team(tid, cx);
                        }
                        if let Some(ch_id) = channel_id
                            && self.selected_channel_id.as_deref() != Some(ch_id.as_str())
                        {
                            self.select_channel(ch_id, cx);
                        }
                        if let Some(root_id) = root_post_id {
                            self.open_thread(root_id, window.as_deref_mut(), cx);
                        }
                    }
                }
                servers::WorkspaceTransition::ActivateTab { server_id: _, tab } => {
                    self.apply_activated_tab(tab, window.as_deref_mut(), cx);
                }
            }
        }

        if !dock_popouts.is_empty() {
            self.apply_popout_effects(dock_popouts, window.as_deref_mut(), cx);
        }

        for task in effects.tasks {
            self.spawn_network_task(task, cx);
        }

        for timer in effects.timers {
            self.spawn_unread_timer(timer, cx);
        }

        for conn_timer in effects.connection_timers {
            self.spawn_connection_timer(conn_timer, cx);
        }

        for notif in effects.notifications {
            self.dispatch_posted_notification_for_server(
                notif.server_id.as_str(),
                &notif.session,
                None,
                notif.own_status.as_deref(),
                notif.crt_enabled,
                false,
                None,
                None,
                "",
                "",
                &notif.posted,
            );
        }

        let mut visible_dirty = false;
        let has_popouts = !self.popout_handles.is_empty();
        for vis in effects.visible_ws_events {
            let event_for_popouts = has_popouts.then(|| vis.event.clone());
            if self.handle_websocket_event_for_server(&vis.server_id, vis.event, cx) {
                visible_dirty = true;
            }
            if let Some(event_for_popouts) = event_for_popouts {
                let sid = vis.server_id.clone();
                let main_ent = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let matching: Vec<Entity<popout::PopoutWindowApp>> = main_ent
                        .read_with(cx, |app, _| {
                            app.popout_handles
                                .iter()
                                .filter_map(|(vid, (_, ent))| {
                                    app.server_runtime
                                        .popout_snapshot(vid)
                                        .filter(|s| s.server_id == sid)
                                        .map(|_| ent.clone())
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    for ent in matching {
                        let _ = ent.update(cx, |p, cx| {
                            p.apply_ws_event(&event_for_popouts, cx);
                        });
                    }
                });
            }
        }
        if visible_dirty {
            cx.notify();
        }

        for signal in effects.shell {
            match signal {
                servers::ShellSignal::ActiveServerUrlChanged { server_url, .. } => {
                    if self.session.is_none()
                        && let Some(w) = window.as_deref_mut()
                        && let Some(views) = self.main_views.as_ref()
                    {
                        views.server_input.update(cx, |state, cx| {
                            state.set_value(server_url, w, cx);
                        });
                    }
                    self.refresh_app_menus(cx);
                    cx.notify();
                }
                servers::ShellSignal::ServersChanged => {
                    self.refresh_app_menus(cx);
                    self.refresh_tray_menu(cx);
                    cx.notify();
                }
                servers::ShellSignal::TabsChanged
                | servers::ShellSignal::ServerSessionExpired { .. }
                | servers::ShellSignal::ActiveServerCompatibilityChanged => {
                    self.refresh_app_menus(cx);
                    cx.notify();
                }
                servers::ShellSignal::BadgesChanged(_) => {
                    self.refresh_shell_badges(cx);
                    cx.notify();
                }
                servers::ShellSignal::ActiveServerConnectionChanged => cx.notify(),
            }
        }
    }

    fn connect_server_websocket(
        &mut self,
        server_id: servers::ServerId,
        generation: servers::WsGeneration,
        server_url: String,
        token: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(mut prev) = self.ws_handles.remove(&server_id) {
            prev.shutdown();
        }
        let (handle, rx) = websocket::start_websocket_client(server_url, token);
        self.ws_handles.insert(server_id.clone(), handle);

        cx.spawn(async move |this, cx| {
            while let Some(batch) = rx.recv_batch().await {
                let mut should_continue = true;
                let _ = this.update(cx, |this, cx| {
                    for event in batch {
                        let Some(fx) = this
                            .server_runtime
                            .on_ws_event(&server_id, generation, event)
                        else {
                            should_continue = false;
                            return;
                        };
                        if !fx.is_empty() {
                            this.apply_runtime_effects(fx, None, cx);
                        }
                    }
                });
                if !should_continue {
                    break;
                }
            }
        })
        .detach();
    }

    fn spawn_network_task(&mut self, task: servers::NetworkTask, cx: &mut Context<Self>) {
        match task {
            servers::NetworkTask::ValidateStoredSession {
                server_id,
                auth_generation,
                server_url,
                token,
                ..
            } => {
                let client = self.http_client.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { client.restore_session(&server_url, &token) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let fx = this.server_runtime.on_session_restored(
                            &server_id,
                            auth_generation,
                            result,
                        );
                        this.apply_runtime_effects(fx, None, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            servers::NetworkTask::FetchTeamsUnread {
                server_id,
                generation,
                session,
            } => {
                let client = self.http_client.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { client.session(&session)?.teams().unreads() })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let fx = this
                            .server_runtime
                            .finish_unread_sync(&server_id, generation, result);
                        this.apply_runtime_effects(fx, None, cx);
                    });
                })
                .detach();
            }
            servers::NetworkTask::FetchRemoteInfo {
                server_id,
                server_url,
                is_canonical_check,
            } => {
                let client = self.http_client.clone();
                cx.spawn(async move |this, cx| {
                    let url_for_probe = server_url.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            use servers::ServerProbe as _;
                            client.probe(&url_for_probe)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let fx = this.server_runtime.on_remote_info(
                            &server_id,
                            &server_url,
                            is_canonical_check,
                            result,
                        );
                        this.apply_runtime_effects(fx, None, cx);
                        this.refresh_app_menus(cx);
                    });
                })
                .detach();
            }
            servers::NetworkTask::PingServer {
                server_id,
                generation,
                server_url,
            } => {
                let client = self.http_client.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { client.ping(&server_url) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let fx = this
                            .server_runtime
                            .on_ping_result(&server_id, generation, result);
                        this.apply_runtime_effects(fx, None, cx);
                    });
                })
                .detach();
            }
            servers::NetworkTask::LogoutRemote { session } => {
                let client = self.http_client.clone();
                cx.background_executor()
                    .spawn(async move {
                        if let Ok(mm) = client.session(&session)
                            && let Err(err) = mm.me().logout()
                        {
                            eprintln!("Warning: server logout request failed: {err}");
                        }
                    })
                    .detach();
            }
        }
    }

    fn spawn_connection_timer(
        &mut self,
        timer: servers::ConnectionTimerEffect,
        cx: &mut Context<Self>,
    ) {
        let delay = match &timer {
            servers::ConnectionTimerEffect::LoadingCeiling { delay, .. }
            | servers::ConnectionTimerEffect::Retry { delay, .. }
            | servers::ConnectionTimerEffect::PingProbe { delay, .. } => *delay,
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                let fx = match timer {
                    servers::ConnectionTimerEffect::LoadingCeiling {
                        server_id,
                        generation,
                        ..
                    } => this
                        .server_runtime
                        .on_loading_ceiling_elapsed(&server_id, generation),
                    servers::ConnectionTimerEffect::Retry {
                        server_id,
                        generation,
                        ..
                    } => this
                        .server_runtime
                        .on_retry_timer_elapsed(&server_id, generation),
                    servers::ConnectionTimerEffect::PingProbe {
                        server_id,
                        generation,
                        ..
                    } => this
                        .server_runtime
                        .on_ping_timer_elapsed(&server_id, generation),
                };
                this.apply_runtime_effects(fx, None, cx);
            });
        })
        .detach();
    }

    pub(crate) fn clear_active_workspace_caches(&mut self, cx: &mut Context<Self>) {
        if let Some(server_id) = self.server_runtime.active_server_id()
            && let Some(cache) = self.workspace_caches.get_mut(&server_id)
        {
            cache.clear_heavy();
        }
        self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
    }

    pub(crate) fn retry_active_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        match self.server_runtime.retry_connection(&server_id) {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn clear_cache_and_reload_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        match self.server_runtime.clear_cache_and_reload(&server_id) {
            Ok(effects) => {
                if !matches!(
                    effects.workspace,
                    Some(servers::WorkspaceTransition::ReloadActive {
                        clear_caches: true,
                        ..
                    })
                ) {
                    self.clear_active_workspace_caches(cx);
                }
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    fn spawn_unread_timer(&mut self, timer: servers::TimerEffect, cx: &mut Context<Self>) {
        let client = self.http_client.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(timer.delay).await;
            let maybe_req = this
                .update(cx, |this, _cx| {
                    this.server_runtime
                        .begin_unread_sync(&timer.server_id, timer.generation)
                })
                .ok()
                .flatten();
            let Some(req) = maybe_req else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { client.session(&req.session)?.teams().unreads() })
                .await;
            let _ = this.update(cx, |this, cx| {
                let fx =
                    this.server_runtime
                        .finish_unread_sync(&req.server_id, req.generation, result);
                this.apply_runtime_effects(fx, None, cx);
            });
        })
        .detach();
    }

    fn handle_websocket_event_for_server(
        &mut self,
        server_id: &servers::ServerId,
        event: websocket::WebSocketEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_active = self.server_runtime.active_server_id().as_ref() == Some(server_id);
        if !is_active {
            return self.handle_inactive_visible_ws_event(server_id, event, cx);
        }
        match event {
            websocket::WebSocketEvent::Posted(posted) => {
                let Some(current_user_id) = self.session.as_ref().map(|s| s.user.id.clone()) else {
                    return false;
                };
                let channel_id = posted.post.channel_id.clone();
                let is_active_channel =
                    self.selected_channel_id.as_deref() == Some(channel_id.as_str());
                let (is_active_thread, timeline_updated) = {
                    let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
                    let is_active_thread = server_cache.active_thread.as_ref().is_some_and(|t| {
                        t.channel_id == channel_id
                            && (posted.post.root_id == t.root_post_id
                                || posted.post.id == t.root_post_id)
                    });
                    let mut timeline_updated = false;
                    if let Some(cache) = server_cache.chat_caches.get_mut(&channel_id)
                        && cache.has_loaded_once
                    {
                        timeline_updated =
                            chat::append_realtime_post_to_cache(cache, posted.post.clone());
                    }
                    if let Some(thread) = server_cache.active_thread.as_mut()
                        && chat::append_realtime_post_to_thread(thread, posted.post.clone())
                    {
                        self.thread_scroller.scroll_to_bottom();
                    }
                    (is_active_thread, timeline_updated)
                };

                let crt_enabled = self.display_settings().collapsed_reply_threads;
                if let Some(sidebar) = self.sidebar_data.as_mut() {
                    mattermost::apply_posted_to_sidebar(
                        sidebar,
                        &current_user_id,
                        &posted.post,
                        &posted.mentions,
                        is_active_channel,
                        is_active_thread,
                        crt_enabled,
                    );
                }

                if is_active_channel && timeline_updated {
                    self.rebuild_active_timeline(false, cx);
                }

                self.hydrate_post_files_if_missing(server_id.clone(), &posted.post, cx);

                if !posted.post.user_id.is_empty() {
                    self.ensure_user_statuses_loaded(
                        std::iter::once(posted.post.user_id.as_str()),
                        cx,
                    );
                }

                self.handle_posted_notification(&posted, cx);
                search::apply_posted_to_rhs_list(
                    self.search.mode,
                    &mut self.search.results,
                    &posted.post,
                );
                self.sync_tab_unreads_from_sidebar();
                true
            }
            websocket::WebSocketEvent::StatusChange { user_id, status } => {
                let own_user_id = self.session.as_ref().map(|s| s.user.id.as_str());
                let statuses = self
                    .sidebar_data
                    .as_mut()
                    .map(|s| &mut s.statuses_by_user_id);
                apply_status_change(
                    own_user_id,
                    &mut self.own_status,
                    &mut self.own_dnd_end_time,
                    statuses,
                    user_id,
                    status,
                )
            }
            websocket::WebSocketEvent::UserUpdated(user) => {
                self.apply_updated_user(user);
                true
            }
            websocket::WebSocketEvent::PreferenceChanged(pref) => {
                self.handle_preference_sync(vec![pref], false)
            }
            websocket::WebSocketEvent::PreferencesChanged(prefs) => {
                self.handle_preference_sync(prefs, false)
            }
            websocket::WebSocketEvent::PreferencesDeleted(prefs) => {
                self.handle_preference_sync(prefs, true)
            }
            websocket::WebSocketEvent::PostEdited(edited_post) => self
                .apply_post_mutation_across_views(
                    |cache| chat::apply_post_edited_to_cache(cache, &edited_post),
                    |thread| chat::apply_post_edited_to_thread(thread, &edited_post),
                    |mode, results| {
                        search::apply_post_edited_to_rhs_list(mode, results, &edited_post)
                    },
                    cx,
                ),
            websocket::WebSocketEvent::PostDeleted(deleted_post) => self
                .apply_post_mutation_across_views(
                    |cache| chat::apply_post_deleted_to_cache(cache, &deleted_post.id),
                    |thread| chat::apply_post_deleted_to_thread(thread, &deleted_post.id),
                    |mode, results| {
                        search::apply_post_deleted_to_rhs_list(mode, results, &deleted_post.id)
                    },
                    cx,
                ),
            websocket::WebSocketEvent::Hello { .. }
            | websocket::WebSocketEvent::ChannelViewed
            | websocket::WebSocketEvent::MultipleChannelsViewed
            | websocket::WebSocketEvent::ChannelMemberUpdated
            | websocket::WebSocketEvent::Other => false,
        }
    }

    /// Routes live WebSocket mutations into the retained `ServerWorkspaceCache` of an
    /// inactive **Server** that is kept visible by open **Popout Windows** (`ADR-0004`).
    fn handle_inactive_visible_ws_event(
        &mut self,
        server_id: &servers::ServerId,
        event: websocket::WebSocketEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut post_to_hydrate: Option<mattermost::Post> = None;
        let changed = {
            let Some(server_cache) = self.workspace_caches.get_mut(server_id) else {
                return false;
            };
            match event {
                websocket::WebSocketEvent::Posted(posted) => {
                    let mut changed = false;
                    let channel_id = posted.post.channel_id.clone();
                    if let Some(cache) = server_cache.chat_caches.get_mut(&channel_id)
                        && cache.has_loaded_once
                        && chat::append_realtime_post_to_cache(cache, posted.post.clone())
                    {
                        changed = true;
                    }
                    if let Some(thread) = server_cache.active_thread.as_mut()
                        && chat::append_realtime_post_to_thread(thread, posted.post.clone())
                    {
                        changed = true;
                    }
                    if changed && post_needs_file_hydration(&posted.post) {
                        post_to_hydrate = Some(posted.post);
                    }
                    changed
                }
                websocket::WebSocketEvent::PostEdited(edited_post) => {
                    let mut changed = false;
                    for cache in server_cache.chat_caches.values_mut() {
                        if chat::apply_post_edited_to_cache(cache, &edited_post) {
                            changed = true;
                        }
                    }
                    if let Some(thread) = server_cache.active_thread.as_mut()
                        && chat::apply_post_edited_to_thread(thread, &edited_post)
                    {
                        changed = true;
                    }
                    changed
                }
                websocket::WebSocketEvent::PostDeleted(deleted_post) => {
                    let mut changed = false;
                    for cache in server_cache.chat_caches.values_mut() {
                        if chat::apply_post_deleted_to_cache(cache, &deleted_post.id) {
                            changed = true;
                        }
                    }
                    if let Some(thread) = server_cache.active_thread.as_mut()
                        && chat::apply_post_deleted_to_thread(thread, &deleted_post.id)
                    {
                        changed = true;
                    }
                    changed
                }
                websocket::WebSocketEvent::UserUpdated(user) => {
                    let picture_updated =
                        server_cache
                            .users_by_id
                            .get(&user.id)
                            .is_some_and(|existing| {
                                user.last_picture_update > 0
                                    && existing.last_picture_update != user.last_picture_update
                            });
                    if picture_updated {
                        server_cache.avatars.remove(&user.id);
                    }
                    server_cache.users_by_id.insert(user.id.clone(), user);
                    true
                }
                _ => false,
            }
        };
        if let Some(post) = post_to_hydrate {
            self.hydrate_post_files_if_missing(server_id.clone(), &post, cx);
        }
        changed
    }

    fn apply_post_mutation_across_views(
        &mut self,
        update_cache: impl Fn(&mut chat::ChannelChatCache) -> bool,
        update_thread: impl Fn(&mut chat::ActiveThreadState) -> bool,
        update_rhs: impl Fn(search::RhsMode, &mut Vec<search::SearchResultItem>) -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut updated_active_channel = false;
        let mut changed = false;
        let active_channel = self.selected_channel_id.clone();
        if let Some(server_cache) = self.ensure_active_cache_mut() {
            for (ch_id, cache) in &mut server_cache.chat_caches {
                if update_cache(cache) {
                    changed = true;
                    if active_channel.as_deref() == Some(ch_id.as_str()) {
                        updated_active_channel = true;
                    }
                }
            }
            if let Some(thread) = server_cache.active_thread.as_mut()
                && update_thread(thread)
            {
                changed = true;
            }
        }
        if update_rhs(self.search.mode, &mut self.search.results) {
            changed = true;
        }
        if updated_active_channel {
            self.rebuild_active_timeline(true, cx);
        }
        changed
    }

    fn handle_preference_sync(&mut self, prefs: Vec<Preference>, deleted: bool) -> bool {
        let mut cached_posts = HashMap::new();
        if !deleted && self.search.mode == search::RhsMode::SavedMessages {
            for pref in &prefs {
                if pref.is_flagged_post_saved()
                    && let Some(post) = self.find_post(&pref.name).cloned().or_else(|| {
                        self.search
                            .results
                            .iter()
                            .find(|item| item.post.id == pref.name)
                            .map(|item| item.post.clone())
                    })
                {
                    cached_posts.insert(pref.name.clone(), post);
                }
            }
        }
        let changed = apply_preference_sync_events(
            &mut self.preferences,
            prefs,
            deleted,
            self.search.mode,
            &mut self.search.results,
            |id| cached_posts.get(id).cloned(),
        );
        if changed {
            self.sync_active_runtime_state();
        }
        changed
    }

    fn server_display_name_for_notification(&self, server_id: &str, server_url: &str) -> String {
        let id = servers::ServerId(server_id.to_string());
        if let Some(entry) = self.server_runtime.server_by_id(&id)
            && !entry.name.trim().is_empty()
        {
            return entry.name.trim().to_string();
        }
        server_url
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("Mattermost")
            .to_string()
    }

    fn dispatch_posted_notification_for_server(
        &self,
        server_id: &str,
        session: &LoginSuccess,
        member: Option<&mattermost::ChannelMember>,
        own_status: Option<&str>,
        crt_enabled: bool,
        window_is_active: bool,
        active_channel_id: Option<&str>,
        active_thread_root_id: Option<&str>,
        fallback_channel_display_name: &str,
        fallback_sender_name: &str,
        posted: &websocket::PostedEvent,
    ) {
        let current_user = &session.user;
        let decision =
            notifications::should_skip_notification(&notifications::NotificationContext {
                post: &posted.post,
                current_user,
                member,
                channel_type: &posted.channel_type,
                own_status,
                mentions: &posted.mentions,
                followers: &posted.followers,
                crt_enabled,
                window_is_active,
                active_channel_id,
                active_thread_root_id,
            });
        if decision != notifications::NotificationDecision::Notify {
            return;
        }

        let display_name =
            self.server_display_name_for_notification(server_id, &session.server_url);
        let server_label =
            notifications::notification_server_label(self.server_runtime.len(), &display_name);
        let channel_display_name = if !posted.channel_display_name.trim().is_empty() {
            posted.channel_display_name.as_str()
        } else {
            fallback_channel_display_name
        };
        let sender_name = if !posted.sender_name.trim().is_empty() {
            posted.sender_name.as_str()
        } else {
            fallback_sender_name
        };

        let formatted = notifications::format_notification(
            server_label,
            channel_display_name,
            &posted.channel_type,
            sender_name,
            &posted.post,
        );
        let sound_enabled = notifications::is_desktop_sound_enabled(member, current_user);
        let sound = notifications::get_desktop_notification_sound(member, current_user);
        let root_post_id = if crt_enabled && !posted.post.root_id.is_empty() {
            Some(posted.post.root_id.clone())
        } else {
            None
        };

        notifications::send_desktop_notification(
            formatted,
            sound_enabled,
            sound,
            notifications::NotificationClickTarget {
                server_id: server_id.to_string(),
                team_id: posted.team_id.clone(),
                channel_id: posted.post.channel_id.clone(),
                root_post_id,
            },
            self.notification_click_tx.clone(),
        );
    }

    fn handle_posted_notification(
        &mut self,
        posted: &websocket::PostedEvent,
        _cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let server_id = self
            .server_runtime
            .active_server_id()
            .map(|id| id.0)
            .unwrap_or_default();
        let member = self
            .sidebar_data
            .as_ref()
            .and_then(|s| s.members_by_channel.get(&posted.post.channel_id));
        let crt_enabled = self.display_settings().collapsed_reply_threads;
        let active_thread_root_id = self.active_thread_root_id();
        let fallback_channel_display_name = self
            .sidebar_data
            .as_ref()
            .and_then(|s| s.channels.iter().find(|c| c.id == posted.post.channel_id))
            .map(|c| c.display_name.as_str())
            .unwrap_or("");
        let fallback_sender_name = self
            .active_cache()
            .and_then(|c| c.users_by_id.get(&posted.post.user_id))
            .map(|u| u.username.as_str())
            .unwrap_or("");

        self.dispatch_posted_notification_for_server(
            &server_id,
            session,
            member,
            self.own_status.as_deref(),
            crt_enabled,
            self.window_is_active,
            self.selected_channel_id.as_deref(),
            active_thread_root_id.as_deref(),
            fallback_channel_display_name,
            fallback_sender_name,
            posted,
        );
    }

    fn navigate_to_notification(
        &mut self,
        target: notifications::NotificationClickTarget,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let leaving = window
            .as_deref_mut()
            .and_then(|w| self.capture_active_session_context(w, cx));
        match self.server_runtime.on_notification_click(target, leaving) {
            Ok(effects) => {
                self.apply_runtime_effects(effects, window, cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    fn restore_saved_session(&mut self, cx: &mut Context<Self>) {
        let config_path = self.desktop.config_path();
        let credential_scope = self.desktop.credential_scope();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move {
                    servers::ServerRuntime::open(
                        servers::RuntimeConfig::with_path(config_path),
                        Box::new(servers::KeyringCredentialStore::new(credential_scope)),
                    )
                    .map_err(|err| err.to_string())
                })
                .await;

            let Some(entity) = this.upgrade() else {
                return;
            };
            let _ = cx.update(|cx| {
                let main_handle = entity.read(cx).main_window_handle;
                let opened_cell = std::rc::Rc::new(std::cell::RefCell::new(Some(opened)));
                if let Some(handle) = main_handle {
                    let cell_for_win = std::rc::Rc::clone(&opened_cell);
                    let updated = handle.update(cx, |_, window, cx| {
                        if let Some(opened) = cell_for_win.borrow_mut().take() {
                            let _ = entity.update(cx, |this, cx| {
                                this.finish_restore_saved_session(opened, Some(window), cx);
                            });
                        }
                    });
                    if updated.is_ok() {
                        return;
                    }
                }
                if let Some(opened) = opened_cell.borrow_mut().take() {
                    let _ = entity.update(cx, |this, cx| {
                        this.finish_restore_saved_session(opened, None, cx);
                    });
                }
            });
        })
        .detach();
    }

    fn finish_restore_saved_session(
        &mut self,
        opened: Result<(servers::ServerRuntime, servers::RuntimeEffects), String>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.is_restoring_session = false;
        match opened {
            Ok((rt, effects)) => {
                self.server_runtime = rt;
                self.apply_runtime_effects(effects, window, cx);
            }
            Err(err) => {
                eprintln!("Warning: failed to load server config: {err}");
                self.error_message = Some(err.into());
            }
        }
        cx.notify();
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

    fn on_filter_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.filter_query = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_search_input_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus => {
                self.search.dropdown_open = true;
                cx.notify();
            }
            InputEvent::Change => {
                self.search.query = state.read(cx).value().to_string();
                self.search.dropdown_open = true;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                self.search.query = state.read(cx).value().to_string();
                self.search.dropdown_open = false;
                self.submit_search(0, Some(window), cx);
            }
            _ => {}
        }
    }

    fn on_add_server_url_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let url = state.read(cx).value().to_string();
                self.schedule_add_server_validation(url, window, cx);
            }
            InputEvent::PressEnter { .. } => {
                if self.add_server_form.can_connect() {
                    self.commit_add_server_form(window, cx);
                }
            }
            _ => {}
        }
    }

    fn on_add_server_name_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                if !self.add_server_syncing_name {
                    let name = state.read(cx).value().to_string();
                    self.add_server_form.on_name_changed(name);
                }
            }
            InputEvent::PressEnter { .. } => {
                if self.add_server_form.can_connect() {
                    self.commit_add_server_form(window, cx);
                }
            }
            _ => {}
        }
    }

    fn schedule_add_server_validation(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation = self.add_server_form.on_url_changed(url.clone());
        cx.notify();
        if url.trim().is_empty() {
            return;
        }

        let entries = self.server_runtime.config_snapshot();
        let client = self.http_client.clone();
        let entity = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(450))
                    .await;

                let is_current = cx
                    .update(|_, cx| {
                        entity
                            .read_with(cx, |this, _| {
                                this.add_server_form.validation_generation == generation
                            })
                            .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !is_current {
                    return;
                }

                let result = cx
                    .background_executor()
                    .spawn(async move {
                        servers::validate_server_url_against_entries(&url, &entries, None, &client)
                    })
                    .await;

                let _ = cx.update(|window, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        if this
                            .add_server_form
                            .apply_validation_result(generation, result)
                        {
                            if !this.add_server_form.name_manually_edited {
                                let suggested = this.add_server_form.name_text.clone();
                                this.add_server_syncing_name = true;
                                if let Some(views) = this.main_views.as_ref() {
                                    views.add_server_name_input.update(cx, |state, cx| {
                                        state.set_value(suggested, window, cx);
                                    });
                                }
                                this.add_server_syncing_name = false;
                            }
                            cx.notify();
                        }
                    });
                });
            })
            .detach();
    }

    pub(crate) fn open_add_server_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_server_form.open_modal();
        self.add_server_syncing_name = true;
        self.views().add_server_url_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.views().add_server_name_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        self.add_server_syncing_name = false;
        cx.notify();
    }

    pub(crate) fn close_add_server_modal(&mut self, cx: &mut Context<Self>) {
        self.add_server_form.close_modal();
        cx.notify();
    }

    fn capture_active_session_context(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<servers::ActiveSessionContext> {
        self.session.as_ref()?;
        self.sync_composer_drafts(window, cx);
        self.flush_composer_drafts_to_runtime(window, cx);
        Some(servers::ActiveSessionContext {
            crt_enabled: self.display_settings().collapsed_reply_threads,
            own_status: self.own_status.clone(),
            navigation: servers::ServerNavigationState {
                active_team_id: self.active_team_id.clone(),
                selected_channel_id: self.selected_channel_id.clone(),
                active_thread_root_id: self.active_thread_root_id(),
                composer_drafts: self.composer_drafts.clone(),
            },
        })
    }

    pub(crate) fn commit_add_server_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let leaving = self.capture_active_session_context(window, cx);
        match self
            .add_server_form
            .commit(&mut self.server_runtime, leaving)
        {
            Ok((_saved_id, effects)) => {
                self.add_server_syncing_name = true;
                self.views().add_server_url_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
                self.views().add_server_name_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
                self.add_server_syncing_name = false;
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    fn on_edit_server_url_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let url = state.read(cx).value().to_string();
                self.schedule_edit_server_validation(url, window, cx);
            }
            InputEvent::PressEnter { .. } => {
                if self.edit_server_form.can_save() {
                    self.commit_edit_server_form(window, cx);
                }
            }
            _ => {}
        }
    }

    fn on_edit_server_name_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                if !self.edit_server_syncing_name {
                    let name = state.read(cx).value().to_string();
                    self.edit_server_form.on_name_changed(name);
                }
            }
            InputEvent::PressEnter { .. } => {
                if self.edit_server_form.can_save() {
                    self.commit_edit_server_form(window, cx);
                }
            }
            _ => {}
        }
    }

    fn schedule_edit_server_validation(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(generation) = self.edit_server_form.on_url_changed(url.clone()) else {
            cx.notify();
            return;
        };
        cx.notify();

        let exclude_id = self
            .edit_server_form
            .editing_server_id
            .as_ref()
            .map(|id| id.0.clone());
        let entries = self.server_runtime.config_snapshot();
        let client = self.http_client.clone();
        let entity = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(450))
                    .await;

                let is_current = cx
                    .update(|_, cx| {
                        entity
                            .read_with(cx, |this, _| {
                                this.edit_server_form.validation_generation == generation
                            })
                            .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !is_current {
                    return;
                }

                let result = cx
                    .background_executor()
                    .spawn(async move {
                        servers::validate_server_url_against_entries(
                            &url,
                            &entries,
                            exclude_id.as_deref(),
                            &client,
                        )
                    })
                    .await;

                let _ = cx.update(|window, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        if this
                            .edit_server_form
                            .apply_validation_result(generation, result)
                        {
                            if !this.edit_server_form.name_manually_edited {
                                let suggested = this.edit_server_form.name_text.clone();
                                this.edit_server_syncing_name = true;
                                if let Some(views) = this.main_views.as_ref() {
                                    views.edit_server_name_input.update(cx, |state, cx| {
                                        state.set_value(suggested, window, cx);
                                    });
                                }
                                this.edit_server_syncing_name = false;
                            }
                            cx.notify();
                        }
                    });
                });
            })
            .detach();
    }

    pub(crate) fn open_edit_server_modal(
        &mut self,
        server_id: &servers::ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.server_runtime.server_by_id(server_id).cloned() else {
            return;
        };
        let remote_info = self.server_runtime.remote_info(server_id).cloned();
        self.edit_server_form
            .open_for_server(&server, remote_info.as_ref());
        self.edit_server_syncing_name = true;
        self.views().edit_server_url_input.update(cx, |state, cx| {
            state.set_value(server.url, window, cx);
        });
        self.views().edit_server_name_input.update(cx, |state, cx| {
            state.set_value(server.name, window, cx);
            state.focus(window, cx);
        });
        self.edit_server_syncing_name = false;
        cx.notify();
    }

    pub(crate) fn close_edit_server_modal(&mut self, cx: &mut Context<Self>) {
        self.edit_server_form.close_modal();
        cx.notify();
    }

    pub(crate) fn commit_edit_server_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.edit_server_form.commit(&mut self.server_runtime) {
            Ok((_edited_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn prompt_remove_server(
        &mut self,
        server_id: &servers::ServerId,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.server_runtime.server_by_id(server_id) else {
            return;
        };
        let server_name = if server.name.is_empty() {
            server.url.clone()
        } else {
            server.name.clone()
        };
        self.server_confirm_action = Some(servers::ServerConfirmAction::RemoveServer {
            server_id: server_id.clone(),
            server_name,
        });
        cx.notify();
    }

    pub(crate) fn prompt_clear_server_data(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self.edit_server_form.editing_server_id.clone() else {
            return;
        };
        let Some(server) = self.server_runtime.server_by_id(&server_id) else {
            return;
        };
        let server_name = if server.name.is_empty() {
            server.url.clone()
        } else {
            server.name.clone()
        };
        self.server_confirm_action = Some(servers::ServerConfirmAction::ClearServerData {
            server_id,
            server_name,
        });
        cx.notify();
    }

    pub(crate) fn prompt_clear_active_server_data(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let Some(server) = self.server_runtime.server_by_id(&server_id) else {
            return;
        };
        let server_name = if server.name.is_empty() {
            server.url.clone()
        } else {
            server.name.clone()
        };
        self.server_confirm_action = Some(servers::ServerConfirmAction::ClearServerData {
            server_id,
            server_name,
        });
        cx.notify();
    }

    pub(crate) fn prompt_clear_all_data(&mut self, cx: &mut Context<Self>) {
        self.server_confirm_action = Some(servers::ServerConfirmAction::ClearAllData);
        cx.notify();
    }

    pub(crate) fn close_server_confirm_modal(&mut self, cx: &mut Context<Self>) {
        self.server_confirm_action = None;
        cx.notify();
    }

    pub(crate) fn execute_server_confirm_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = self.server_confirm_action.take() else {
            return;
        };
        let toast = match &action {
            servers::ServerConfirmAction::ClearServerData { server_id, .. } => {
                if self.edit_server_form.is_modal_open
                    && self.edit_server_form.editing_server_id.as_ref() == Some(server_id)
                {
                    self.edit_server_form.close_modal();
                }
                Some("Cleared server data.")
            }
            servers::ServerConfirmAction::ClearAllData => {
                if self.edit_server_form.is_modal_open {
                    self.edit_server_form.close_modal();
                }
                Some("Cleared all server data.")
            }
            servers::ServerConfirmAction::RemoveServer { server_id, .. } => {
                if self.edit_server_form.editing_server_id.as_ref() == Some(server_id) {
                    self.edit_server_form.close_modal();
                }
                None
            }
        };
        match self.server_runtime.execute_confirm(action) {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                if let Some(msg) = toast {
                    self.show_toast(msg, false, cx);
                }
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn open_search(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.search.dropdown_open = true;
        if let Some(window) = window {
            self.views()
                .search_input
                .update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    fn apply_rhs_transition(
        &mut self,
        action: search::RhsAction,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> search::RhsTransition {
        let transition = search::transition_rhs(self.search.mode, action);
        self.search.mode = transition.next_mode;
        if transition.clear_thread
            && let Some(cache) = self.ensure_active_cache_mut()
        {
            cache.active_thread = None;
        }
        if transition.clear_search_query {
            self.search.query.clear();
            self.search.last_submitted_query = None;
            if let Some(window) = window {
                self.views().search_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
            }
        }
        transition
    }

    pub(crate) fn close_rhs(&mut self, cx: &mut Context<Self>) {
        if self.search.mode != search::RhsMode::Closed
            || self.search.dropdown_open
            || self.active_thread_root_id().is_some()
        {
            self.apply_rhs_transition(search::RhsAction::Close, None, cx);
            self.search.dropdown_open = false;
            cx.notify();
        }
    }

    pub(crate) fn toggle_recent_mentions(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.search.dropdown_open = false;
        let transition =
            self.apply_rhs_transition(search::RhsAction::ToggleRecentMentions, window, cx);
        if transition.should_fetch {
            self.fetch_recent_mentions(0, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn fetch_recent_mentions(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(terms) = search::build_recent_mentions_query(&session.user) else {
            self.search.request_seq = self.search.request_seq.wrapping_add(1);
            self.search.is_loading = false;
            self.search.error = None;
            self.search.results.clear();
            self.search.has_searched = true;
            self.search.has_more = false;
            self.search.page = 0;
            cx.notify();
            return;
        };

        self.search.request_seq = self.search.request_seq.wrapping_add(1);
        let req_seq = self.search.request_seq;
        self.search.is_loading = true;
        self.search.error = None;
        self.search.has_searched = true;
        self.search.page = page;
        if page == 0 {
            self.search.results.clear();
            self.search.has_more = false;
        }
        cx.notify();

        let tz_offset = search::time_zone_offset_seconds(&self.display_settings().timezone);
        let request = mattermost::PostSearchRequest::recent_mentions(terms, tz_offset, page);
        let known_user_ids = self.known_active_user_ids();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.posts()
                        .search(None, &request, &known_user_ids)
                        .map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.apply_rhs_post_list_payload(
                    req_seq,
                    search::RhsMode::RecentMentions,
                    None,
                    page,
                    Some(mattermost::PostSearchRequest::RECENT_MENTIONS_PER_PAGE),
                    result,
                    cx,
                );
            });
        })
        .detach();
    }

    pub(crate) fn toggle_saved_messages(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.search.dropdown_open = false;
        let transition =
            self.apply_rhs_transition(search::RhsAction::ToggleSavedMessages, window, cx);
        if transition.should_fetch {
            self.fetch_saved_messages(cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn fetch_saved_messages(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };

        self.search.request_seq = self.search.request_seq.wrapping_add(1);
        let req_seq = self.search.request_seq;
        self.search.is_loading = true;
        self.search.error = None;
        self.search.has_searched = true;
        self.search.page = 0;
        self.search.has_more = false;
        self.search.results.clear();
        cx.notify();

        let known_user_ids = self.known_active_user_ids();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.posts().saved(&known_user_ids).map_err(|e| e.to_string()) })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.apply_rhs_post_list_payload(
                    req_seq,
                    search::RhsMode::SavedMessages,
                    None,
                    0,
                    None,
                    result,
                    cx,
                );
            });
        })
        .detach();
    }

    fn apply_rhs_post_list_payload(
        &mut self,
        req_seq: u64,
        expected_mode: search::RhsMode,
        expected_query: Option<&str>,
        page: usize,
        page_size: Option<usize>,
        result: Result<mattermost::PostSearchPayload, String>,
        cx: &mut Context<Self>,
    ) {
        if self.search.request_seq != req_seq || self.search.mode != expected_mode {
            return;
        }
        if let Some(query) = expected_query
            && self.search.last_submitted_query.as_deref() != Some(query)
        {
            return;
        }
        self.search.is_loading = false;
        match result {
            Ok(mut payload) => {
                let users = std::mem::take(&mut payload.users);
                if let Some(server_id) = self.server_runtime.active_server_id() {
                    self.merge_users_for_server(&server_id, users, cx);
                }
                self.ensure_post_authors_statuses_loaded(&payload.post_list.posts, cx);
                let post_list = payload.post_list;
                let returned_count = post_list.order.len();
                let mut new_items = Vec::with_capacity(returned_count);
                for post_id in &post_list.order {
                    if let Some(post) = post_list.posts.get(post_id) {
                        let matches = post_list.matches.get(post_id).cloned().unwrap_or_default();
                        new_items.push(search::SearchResultItem {
                            post: post.clone(),
                            matches,
                        });
                    }
                }
                let missing_channels: Vec<String> = new_items
                    .iter()
                    .map(|item| item.post.channel_id.clone())
                    .collect();
                if page == 0 {
                    self.search.results = new_items;
                } else {
                    self.search.results.extend(new_items);
                }
                self.search.has_more = page_size.is_some_and(|size| returned_count >= size);
                self.search.error = None;
                self.ensure_channels_loaded(missing_channels, cx);
            }
            Err(err) => {
                self.search.error = Some(err.into());
            }
        }
        cx.notify();
    }

    pub(crate) fn close_search_dropdown(&mut self, cx: &mut Context<Self>) {
        if self.search.dropdown_open {
            self.search.dropdown_open = false;
            cx.notify();
        }
    }

    pub(crate) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.query.clear();
        self.search.error = None;
        self.search.results.clear();
        self.search.has_searched = false;
        self.search.has_more = false;
        self.search.page = 0;
        self.search.last_submitted_query = None;
        self.views().search_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn insert_search_modifier(
        &mut self,
        prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated = search::insert_modifier_prefix(&self.search.query, prefix);
        self.search.query = updated.clone();
        self.views().search_input.update(cx, |state, cx| {
            state.set_value(updated, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn apply_search_autocomplete(
        &mut self,
        completed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated = search::apply_autocomplete_suggestion(&self.search.query, completed);
        self.search.query = updated.clone();
        self.views().search_input.update(cx, |state, cx| {
            state.set_value(updated, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn remove_search_filter(
        &mut self,
        token_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated = search::remove_token_at(&self.search.query, token_index);
        self.search.query = updated.clone();
        self.views().search_input.update(cx, |state, cx| {
            state.set_value(updated.clone(), window, cx);
            state.focus(window, cx);
        });
        if updated.trim().is_empty() {
            self.search.results.clear();
            self.search.has_searched = false;
            self.search.has_more = false;
            self.search.error = None;
            cx.notify();
        } else if self.search.has_searched {
            self.submit_search(0, Some(window), cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn set_search_query_and_run(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search.query = query.clone();
        self.views().search_input.update(cx, |state, cx| {
            state.set_value(query, window, cx);
            state.focus(window, cx);
        });
        self.submit_search(0, Some(window), cx);
    }

    pub(crate) fn submit_search(
        &mut self,
        page: usize,
        _window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let terms = self.search.query.trim().to_string();
        if terms.is_empty() {
            self.search.error =
                Some("Enter a search term or filter (e.g. from:, in:, on:).".into());
            cx.notify();
            return;
        }

        self.apply_rhs_transition(search::RhsAction::OpenSearchResults, None, cx);
        self.search.dropdown_open = false;
        self.search.request_seq = self.search.request_seq.wrapping_add(1);
        let req_seq = self.search.request_seq;
        self.search.is_loading = true;
        self.search.error = None;
        self.search.has_searched = true;
        self.search.page = page;
        if page == 0 {
            self.search.results.clear();
            self.search.has_more = false;
            self.search.last_submitted_query = Some(terms.clone());
            self.search.push_recent_query(&terms);
        }
        cx.notify();

        let team_id = self.active_team_id.clone();
        let request = mattermost::PostSearchRequest {
            terms: terms.clone(),
            is_or_search: self.search.is_or_search,
            time_zone_offset: search::time_zone_offset_seconds(&self.display_settings().timezone),
            include_deleted_channels: self.search.include_deleted_channels,
            page,
            per_page: search::SEARCH_PAGE_SIZE,
        };
        let known_user_ids = self.known_active_user_ids();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.posts()
                        .search(team_id.as_deref(), &request, &known_user_ids)
                        .map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.apply_rhs_post_list_payload(
                    req_seq,
                    search::RhsMode::SearchResults,
                    Some(terms.as_str()),
                    page,
                    Some(search::SEARCH_PAGE_SIZE),
                    result,
                    cx,
                );
            });
        })
        .detach();
    }

    pub(crate) fn resolve_channel(&self, channel_id: &str) -> Option<&mattermost::Channel> {
        self.sidebar_data
            .as_ref()
            .and_then(|data| data.channels.iter().find(|c| c.id == channel_id))
            .or_else(|| {
                self.active_cache()
                    .and_then(|c| c.channels_by_id.get(channel_id))
            })
    }

    pub(crate) fn ensure_channels_loaded(
        &mut self,
        channel_ids: impl IntoIterator<Item = String>,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };

        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        for channel_id in channel_ids {
            if channel_id.is_empty() || !seen.insert(channel_id.clone()) {
                continue;
            }
            let already_in_flight = self
                .workspace_caches
                .get(&server_id)
                .is_some_and(|c| c.in_flight_channel_fetches.contains(&channel_id));
            if self.resolve_channel(&channel_id).is_some() || already_in_flight {
                continue;
            }
            missing.push(channel_id);
        }

        if missing.is_empty() {
            return;
        }
        {
            let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
            for channel_id in &missing {
                server_cache
                    .in_flight_channel_fetches
                    .insert(channel_id.clone());
            }
        }

        let known_user_ids = self.known_active_user_ids();
        cx.spawn(async move |this, cx| {
            let missing_for_bg = missing.clone();
            let (fetched_channels, fetched_users) =
                cx.background_executor()
                    .spawn(async move {
                        let mut channels = Vec::new();
                        let mut dm_user_ids = Vec::new();
                        for cid in missing_for_bg {
                            if let Ok(ch) = mm.channels().get(&cid) {
                                if ch.channel_type == "D"
                                    && let Some(teammate_id) =
                                        mattermost::get_user_id_from_channel_name(
                                            mm.user_id(),
                                            &ch.name,
                                        )
                                    && !known_user_ids.contains(&teammate_id)
                                {
                                    dm_user_ids.push(teammate_id);
                                }
                                channels.push(ch);
                            }
                        }
                        let users = if dm_user_ids.is_empty() {
                            HashMap::new()
                        } else {
                            mm.users().by_ids(&dm_user_ids).unwrap_or_default()
                        };
                        (channels, users)
                    })
                    .await;

            let _ = this.update(cx, |this, cx| {
                let Some(server_cache) = this.workspace_caches.get_mut(&server_id) else {
                    return;
                };
                for cid in &missing {
                    server_cache.in_flight_channel_fetches.remove(cid);
                }
                let updated = !fetched_channels.is_empty() || !fetched_users.is_empty();
                for ch in fetched_channels {
                    server_cache.channels_by_id.insert(ch.id.clone(), ch);
                }
                if !fetched_users.is_empty() {
                    this.merge_users_for_server(&server_id, fetched_users, cx);
                }
                if updated {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn jump_to_search_result(
        &mut self,
        post: mattermost::Post,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let channel_team_id = self
            .resolve_channel(&post.channel_id)
            .map(|ch| ch.team_id.clone());
        let plan = search::plan_rhs_jump(
            &post,
            channel_team_id.as_deref(),
            self.active_team_id.as_deref(),
            self.selected_channel_id.as_deref(),
            self.search.mode,
        );

        if let Some(team_id) = plan.switch_to_team_id {
            self.switch_team(team_id, cx);
            self.pending_jump = plan.select_channel_id.map(|channel_id| PendingJump {
                channel_id,
                thread_root_id: plan.open_thread_root_id,
                post_id: None,
            });
        } else {
            if let Some(channel_id) = plan.select_channel_id {
                self.select_channel(channel_id, cx);
            }
            if let Some(root_id) = plan.open_thread_root_id {
                self.open_thread_in_channel(post.channel_id, root_id, window, cx);
            } else {
                self.show_toast("Jumped to channel", false, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn reply_to_search_result(
        &mut self,
        post: mattermost::Post,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let plan = search::plan_rhs_reply(&post, self.search.mode);
        self.open_thread_in_channel(plan.thread_channel_id, plan.thread_root_post_id, window, cx);
    }

    fn submit_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_loading || self.is_restoring_session {
            return;
        }

        let target_server_id = self.server_runtime.active_server_id();
        let server_url = self
            .server_runtime
            .active_server()
            .map(|s| s.url.clone())
            .unwrap_or_else(|| self.views().server_input.read(cx).value().to_string());
        let login_id = self.views().login_id_input.read(cx).value().to_string();
        let password = self.views().password_input.read(cx).value().to_string();

        self.is_loading = true;
        self.error_message = None;
        self.login_notice = None;
        cx.notify();

        let client = self.http_client.clone();
        let entity = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { client.login(&server_url, &login_id, &password) })
                    .await;

                let _ = cx.update(|window, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.is_loading = false;
                        match result {
                            Ok(session) => match this
                                .server_runtime
                                .sign_in(target_server_id.as_ref(), session)
                            {
                                Ok((_id, effects)) => {
                                    this.apply_runtime_effects(effects, Some(window), cx);
                                }
                                Err(err) => {
                                    this.error_message = Some(err.to_string().into());
                                }
                            },
                            Err(err) => {
                                this.error_message = Some(err.to_string().into());
                            }
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    fn pick_initial_channel(
        data: &TeamSidebarData,
        session: &LoginSuccess,
        display: &settings::DisplaySettings,
    ) -> Option<String> {
        if let Some(town_square) = data
            .channels
            .iter()
            .find(|c| c.name == "town-square" && c.delete_at == 0)
        {
            return Some(town_square.id.clone());
        }
        let sections = build_sidebar_sections_with_display(
            data,
            &session.user,
            None,
            "",
            false,
            display.collapsed_reply_threads,
            display.teammate_name_display.as_str(),
        );
        sections
            .into_iter()
            .flat_map(|s| s.items.into_iter())
            .map(|item| item.channel.id)
            .next()
    }

    fn sync_active_runtime_state(&mut self) {
        self.server_runtime.update_active_session_state(
            self.display_settings().collapsed_reply_threads,
            self.own_status.clone(),
        );
    }

    fn load_initial_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let current_user = self.session.as_ref().map(|s| s.user.clone());
        let request_server_id = self.server_runtime.active_server_id();
        let request_server_url = self
            .server_runtime
            .active_server()
            .map(|s| s.url.clone())
            .unwrap_or_default();

        self.sidebar_loading = true;
        self.sidebar_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.fetch_initial_workspace(current_user.as_ref()) })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this.server_runtime.active_server_id() != request_server_id {
                    return;
                }
                this.sidebar_loading = false;
                match result {
                    Ok(workspace) => {
                        if let Some(active_id) = request_server_id.as_ref() {
                            let loaded_fx = this.server_runtime.on_workspace_loaded(active_id);
                            this.apply_runtime_effects(loaded_fx, None, cx);
                        }
                        this.teams = workspace.teams;
                        if let Some(active_id) = request_server_id.as_ref() {
                            this.workspace_caches
                                .entry(active_id.clone())
                                .or_default()
                                .teams = this.teams.clone();
                        }
                        this.active_team_id = workspace.active_team_id;
                        this.preferences = workspace.preferences;
                        this.server_client_config = workspace.server_client_config;
                        if let Some(active_id) = request_server_id.as_ref() {
                            let fx = this.server_runtime.on_remote_info(
                                active_id,
                                &request_server_url,
                                false,
                                Ok(this.server_client_config.to_remote_info()),
                            );
                            this.apply_runtime_effects(fx, None, cx);
                            this.refresh_app_menus(cx);
                        }
                        this.client_license = workspace.client_license;
                        this.own_status = workspace.own_status.or_else(|| this.own_status.take());
                        this.sync_active_runtime_state();
                        this.own_dnd_end_time = if this.own_status.as_deref() == Some("dnd") {
                            workspace.own_dnd_end_time.or(this.own_dnd_end_time)
                        } else {
                            None
                        };
                        this.sidebar_error = None;
                        if let Some(sidebar) = &workspace.sidebar
                            && let Some(active_id) = request_server_id.as_ref()
                        {
                            this.merge_users_for_server(
                                active_id,
                                sidebar
                                    .users_by_id
                                    .iter()
                                    .map(|(k, v)| (k.clone(), v.clone())),
                                cx,
                            );
                        }
                        let display = this.display_settings();
                        let pending_nav = this.pending_server_nav.take();
                        if let Some(ref nav) = pending_nav
                            && let Some(saved_team_id) = nav.active_team_id.clone()
                            && this.teams.iter().any(|t| t.id == saved_team_id)
                            && this.active_team_id.as_deref() != Some(saved_team_id.as_str())
                        {
                            this.active_team_id = Some(saved_team_id);
                            this.sidebar_data = workspace.sidebar;
                            this.pending_jump =
                                nav.selected_channel_id
                                    .clone()
                                    .map(|channel_id| PendingJump {
                                        channel_id,
                                        thread_root_id: nav.active_thread_root_id.clone(),
                                        post_id: this.pending_focus_post_id.clone(),
                                    });
                            this.load_custom_emojis(cx);
                            this.refresh_sidebar(cx);
                            cx.notify();
                            return;
                        }

                        let restored_channel = pending_nav.as_ref().and_then(|nav| {
                            nav.selected_channel_id.as_ref().and_then(|ch_id| {
                                workspace
                                    .sidebar
                                    .as_ref()
                                    .filter(|s| s.channels.iter().any(|c| &c.id == ch_id))
                                    .map(|_| ch_id.clone())
                            })
                        });
                        let restored_thread = pending_nav
                            .as_ref()
                            .and_then(|nav| nav.active_thread_root_id.clone());

                        let initial_channel = restored_channel.or_else(|| {
                            match (&workspace.sidebar, &this.session) {
                                (Some(sidebar), Some(session)) => {
                                    Self::pick_initial_channel(sidebar, session, &display)
                                }
                                _ => None,
                            }
                        });
                        this.sidebar_data = workspace.sidebar;
                        if let Some(ch_id) = initial_channel {
                            this.select_channel(ch_id.clone(), cx);
                            if let Some(root_id) = restored_thread {
                                this.open_thread_in_channel(ch_id, root_id, None, cx);
                            }
                        } else {
                            this.selected_channel_id = None;
                            this.rebuild_active_timeline(false, cx);
                        }
                        this.sync_active_tab_from_state();
                        this.sync_tab_unreads_from_sidebar();
                        if let Some(active_id) = request_server_id.as_ref() {
                            this.flush_pending_dock_rhs(active_id, cx);
                        }
                        this.load_custom_emojis(cx);
                    }
                    Err(err) => {
                        this.sidebar_error = Some(err.to_string().into());
                        if let Some(active_id) = request_server_id.as_ref() {
                            let fx = this.server_runtime.on_workspace_load_failed(active_id, err);
                            this.apply_runtime_effects(fx, None, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn switch_team(&mut self, team_id: String, cx: &mut Context<Self>) {
        if self.active_team_id.as_deref() == Some(team_id.as_str()) {
            return;
        }
        self.active_team_id = Some(team_id);
        self.selected_channel_id = None;
        self.pending_jump = None;
        self.apply_rhs_transition(search::RhsAction::SwitchTeam, None, cx);
        if let Some(cache) = self.ensure_active_cache_mut() {
            cache.active_timeline = Arc::new(Vec::new());
        }
        self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
        self.refresh_sidebar(cx);
    }

    pub(crate) fn refresh_sidebar(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let current_user = self.session.as_ref().map(|s| s.user.clone());
        let Some(team_id) = self.active_team_id.clone() else {
            self.load_initial_workspace(cx);
            return;
        };
        let preferences = self.preferences.clone();

        self.sidebar_loading = true;
        self.sidebar_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.teams()
                        .sidebar(&team_id, &preferences, current_user.as_ref())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this.server_runtime.active_server_id().as_ref() != Some(&server_id) {
                    return;
                }
                this.sidebar_loading = false;
                match result {
                    Ok(sidebar) => {
                        this.sidebar_error = None;
                        this.merge_users_for_server(
                            &server_id,
                            sidebar
                                .users_by_id
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone())),
                            cx,
                        );
                        if let Some(cache) = this.workspace_caches.get_mut(&server_id) {
                            for ch in &sidebar.channels {
                                cache.channels_by_id.insert(ch.id.clone(), ch.clone());
                            }
                        }
                        if let Some(pending) = this.pending_jump.take() {
                            this.sidebar_data = Some(sidebar);
                            if let Some(post_id) = pending.post_id {
                                this.pending_focus_post_id = Some(post_id);
                            }
                            this.select_channel(pending.channel_id.clone(), cx);
                            if let Some(root_id) = pending.thread_root_id {
                                this.open_thread_in_channel(pending.channel_id, root_id, None, cx);
                            } else if this.pending_focus_post_id.is_none() {
                                this.show_toast("Jumped to channel", false, cx);
                            }
                        } else {
                            let keep_selected = this
                                .selected_channel_id
                                .as_ref()
                                .is_some_and(|id| sidebar.channels.iter().any(|c| &c.id == id));
                            let display = this.display_settings();
                            let picked = if !keep_selected && let Some(session) = &this.session {
                                Self::pick_initial_channel(&sidebar, session, &display)
                            } else {
                                None
                            };
                            this.sidebar_data = Some(sidebar);
                            if let Some(ch_id) = picked {
                                this.select_channel(ch_id, cx);
                            } else if !keep_selected {
                                this.selected_channel_id = None;
                                this.rebuild_active_timeline(false, cx);
                            }
                            this.sync_active_tab_from_state();
                            this.sync_tab_unreads_from_sidebar();
                        }
                        this.flush_pending_dock_rhs(&server_id, cx);
                    }
                    Err(err) => {
                        this.sidebar_error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn toggle_category_collapsed(
        &mut self,
        category_id: String,
        cx: &mut Context<Self>,
    ) {
        let mut updated_category: Option<SidebarCategory> = None;
        if let Some(data) = self.sidebar_data.as_mut()
            && let Some(cat) = data
                .categories
                .categories
                .iter_mut()
                .find(|c| c.id == category_id)
        {
            cat.collapsed = !cat.collapsed;
            updated_category = Some(cat.clone());
        }
        cx.notify();

        if let (Some(mm), Some(team_id), Some(category)) = (
            self.server_session(),
            self.active_team_id.clone(),
            updated_category,
        ) && !category.id.starts_with("local_")
        {
            cx.background_executor()
                .spawn(async move {
                    let _ = mm.teams().update_sidebar_category(&team_id, &category);
                })
                .detach();
        }
    }

    pub(crate) fn toggle_favorite_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let mut categories_to_persist: Vec<SidebarCategory> = Vec::new();
        if let Some(data) = self.sidebar_data.as_mut() {
            let is_dm = data
                .channels
                .iter()
                .find(|c| c.id == channel_id)
                .is_some_and(|c| c.channel_type == "D" || c.channel_type == "G");

            // Ensure a favorites category exists locally if the server omitted it.
            if !data
                .categories
                .categories
                .iter()
                .any(|c| c.category_type == "favorites")
            {
                let fav_id = format!("local_favorites_{}", data.team_id);
                data.categories.order.insert(0, fav_id.clone());
                data.categories.categories.insert(
                    0,
                    SidebarCategory {
                        id: fav_id,
                        team_id: data.team_id.clone(),
                        category_type: "favorites".to_string(),
                        display_name: "Favorites".to_string(),
                        ..Default::default()
                    },
                );
            }

            let currently_favorited = data
                .categories
                .categories
                .iter()
                .any(|c| c.category_type == "favorites" && c.channel_ids.contains(&channel_id));

            if currently_favorited {
                for cat in &mut data.categories.categories {
                    if cat.category_type == "favorites" {
                        cat.channel_ids.retain(|id| id != &channel_id);
                        categories_to_persist.push(cat.clone());
                    }
                }
                let target_type = if is_dm { "direct_messages" } else { "channels" };
                if let Some(target_cat) = data
                    .categories
                    .categories
                    .iter_mut()
                    .find(|c| c.category_type == target_type)
                    && !target_cat.channel_ids.contains(&channel_id)
                {
                    target_cat.channel_ids.push(channel_id.clone());
                    categories_to_persist.push(target_cat.clone());
                }
            } else {
                for cat in &mut data.categories.categories {
                    if cat.category_type != "favorites" && cat.channel_ids.contains(&channel_id) {
                        cat.channel_ids.retain(|id| id != &channel_id);
                        categories_to_persist.push(cat.clone());
                    }
                }
                if let Some(fav_cat) = data
                    .categories
                    .categories
                    .iter_mut()
                    .find(|c| c.category_type == "favorites")
                    && !fav_cat.channel_ids.contains(&channel_id)
                {
                    fav_cat.channel_ids.insert(0, channel_id.clone());
                    categories_to_persist.push(fav_cat.clone());
                }
            }
        }
        cx.notify();

        if let (Some(mm), Some(team_id)) = (self.server_session(), self.active_team_id.clone()) {
            let server_cats: Vec<SidebarCategory> = categories_to_persist
                .into_iter()
                .filter(|c| !c.id.starts_with("local_"))
                .collect();
            if !server_cats.is_empty() {
                cx.background_executor()
                    .spawn(async move {
                        for cat in server_cats {
                            let _ = mm.teams().update_sidebar_category(&team_id, &cat);
                        }
                    })
                    .detach();
            }
        }
    }

    pub(crate) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_query.clear();
        self.views()
            .filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn avatar_image(&self, user_id: &str) -> Option<Arc<gpui_kit::Image>> {
        match self.active_cache()?.avatars.get(user_id) {
            Some(AvatarState::Ready(image)) => Some(image.clone()),
            _ => None,
        }
    }

    pub(crate) fn ensure_avatar_loaded(&mut self, user_id: &str, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.ensure_avatar_loaded_for_server(&server_id, user_id, cx);
    }

    fn ensure_avatar_loaded_for_server(
        &mut self,
        server_id: &servers::ServerId,
        user_id: &str,
        cx: &mut Context<Self>,
    ) {
        let trimmed = user_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(mm) = self.server_session() else {
            return;
        };
        let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
        if server_cache.avatars.contains_key(trimmed) {
            return;
        }
        let target_id = trimmed.to_string();
        let server_id = server_id.clone();
        server_cache
            .avatars
            .insert(target_id.clone(), AvatarState::Loading);

        cx.spawn(async move |this, cx| {
            let fetch_id = target_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { mm.users().avatar(&fetch_id) })
                .await;

            let _ = this.update(cx, |this, cx| {
                let Some(server_cache) = this.workspace_caches.get_mut(&server_id) else {
                    return;
                };
                let next_state = match result {
                    Ok(fetched) => {
                        match detect_image_format(fetched.content_type.as_deref(), &fetched.bytes) {
                            Some(format) => AvatarState::Ready(Arc::new(
                                gpui_kit::Image::from_bytes(format, fetched.bytes),
                            )),
                            None => AvatarState::Failed,
                        }
                    }
                    Err(_) => AvatarState::Failed,
                };
                server_cache.avatars.insert(target_id, next_state);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn file_preview_state(&self, file_id: &str) -> Option<&FilePreviewState> {
        self.active_cache()?.file_previews.get(file_id.trim())
    }

    pub(crate) fn is_image_preview_expanded(&self, file_id: &str) -> bool {
        let override_state = self
            .active_cache()
            .and_then(|c| c.image_preview_overrides.get(file_id.trim()).copied());
        chat::resolve_image_preview_expanded(
            self.display_settings().collapse_previews,
            override_state,
        )
    }

    pub(crate) fn toggle_image_preview(
        &mut self,
        file_id: &str,
        has_preview_image: bool,
        cx: &mut Context<Self>,
    ) {
        let trimmed = file_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let next = !self.is_image_preview_expanded(trimmed);
        if let Some(cache) = self.ensure_active_cache_mut() {
            cache
                .image_preview_overrides
                .insert(trimmed.to_string(), next);
            if next
                && matches!(
                    cache.file_previews.get(trimmed),
                    Some(FilePreviewState::Failed)
                )
            {
                cache.file_previews.remove(trimmed);
            }
        }
        if next {
            self.ensure_file_preview_loaded(trimmed, has_preview_image, cx);
        }
        cx.notify();
    }

    pub(crate) fn ensure_file_preview_loaded(
        &mut self,
        file_id: &str,
        has_preview_image: bool,
        cx: &mut Context<Self>,
    ) {
        let trimmed = file_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
        if server_cache.file_previews.contains_key(trimmed) {
            return;
        }
        let target_id = trimmed.to_string();
        server_cache
            .file_previews
            .insert(target_id.clone(), FilePreviewState::Loading);
        let svg_renderer = cx.svg_renderer();

        cx.spawn(async move |this, cx| {
            let fetch_id = target_id.clone();
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    let files = mm.files();
                    if has_preview_image
                        && let Ok(fetched) = files.fetch_preview(&fetch_id)
                        && let Some(image) = decode_fetched_image(fetched, &svg_renderer)
                    {
                        return Some(image);
                    }
                    files
                        .fetch_raw(&fetch_id)
                        .ok()
                        .and_then(|fetched| decode_fetched_image(fetched, &svg_renderer))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let Some(server_cache) = this.workspace_caches.get_mut(&server_id) else {
                    return;
                };
                let next_state = match decoded {
                    Some(image) => FilePreviewState::Ready(image),
                    None => FilePreviewState::Failed,
                };
                server_cache.file_previews.insert(target_id, next_state);
                cx.notify();
            });
        })
        .detach();
    }

    fn hydrate_post_files_if_missing(
        &mut self,
        server_id: servers::ServerId,
        post: &mattermost::Post,
        cx: &mut Context<Self>,
    ) {
        if !post_needs_file_hydration(post) {
            return;
        }
        let Some(mm) = self.server_session_for(&server_id) else {
            return;
        };
        let post_id = post.id.clone();
        let channel_id = post.channel_id.clone();
        cx.spawn(async move |this, cx| {
            let fetch_id = post_id.clone();
            let fetched = cx
                .background_executor()
                .spawn(async move { mm.posts().get(&fetch_id).ok() })
                .await;
            let Some(hydrated) = fetched else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let mut updated = false;
                if let Some(server_cache) = this.workspace_caches.get_mut(&server_id) {
                    if let Some(cache) = server_cache.chat_caches.get_mut(&channel_id)
                        && cache.posts_by_id.contains_key(&post_id)
                    {
                        cache.posts_by_id.insert(post_id.clone(), hydrated.clone());
                        updated = true;
                    }
                    if let Some(thread) = server_cache.active_thread.as_mut()
                        && thread.posts_by_id.contains_key(&post_id)
                    {
                        thread.posts_by_id.insert(post_id.clone(), hydrated.clone());
                        updated = true;
                    }
                }
                if !updated {
                    return;
                }
                let is_active_server =
                    this.server_runtime.active_server_id().as_ref() == Some(&server_id);
                if is_active_server {
                    if this.selected_channel_id.as_deref() == Some(channel_id.as_str()) {
                        this.rebuild_active_timeline(true, cx);
                    }
                    let images: Vec<(String, bool)> = hydrated
                        .metadata
                        .as_ref()
                        .map(|m| m.files.iter())
                        .into_iter()
                        .flatten()
                        .filter(|f| mattermost::is_image_file(f))
                        .map(|f| (f.id.clone(), f.has_preview_image))
                        .collect();
                    this.ensure_expanded_image_previews(images, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ensure_expanded_image_previews(
        &mut self,
        files: Vec<(String, bool)>,
        cx: &mut Context<Self>,
    ) {
        for (file_id, has_preview_image) in files {
            if self.is_image_preview_expanded(&file_id) {
                self.ensure_file_preview_loaded(&file_id, has_preview_image, cx);
            }
        }
    }

    fn ensure_active_thread_image_previews(&mut self, cx: &mut Context<Self>) {
        let thread_images: Vec<(String, bool)> = self
            .active_cache()
            .and_then(|c| c.active_thread.as_ref())
            .map(|t| {
                t.posts_by_id
                    .values()
                    .flat_map(|p| {
                        p.metadata
                            .as_ref()
                            .map(|m| m.files.iter())
                            .into_iter()
                            .flatten()
                    })
                    .filter(|f| mattermost::is_image_file(f))
                    .map(|f| (f.id.clone(), f.has_preview_image))
                    .collect()
            })
            .unwrap_or_default();
        self.ensure_expanded_image_previews(thread_images, cx);
    }

    fn ensure_post_authors_statuses_loaded(
        &mut self,
        posts: &HashMap<String, mattermost::Post>,
        cx: &mut Context<Self>,
    ) {
        let author_ids: Vec<&str> = posts.values().map(|p| p.user_id.as_str()).collect();
        self.ensure_user_statuses_loaded(author_ids, cx);
    }

    fn merge_users_for_server(
        &mut self,
        server_id: &servers::ServerId,
        users: impl IntoIterator<Item = (String, MattermostUser)>,
        cx: &mut Context<Self>,
    ) {
        let is_active = self.server_runtime.active_server_id().as_ref() == Some(server_id);
        let mut user_ids_to_load = Vec::new();
        {
            let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
            for (id, user) in users {
                let picture_updated = server_cache.users_by_id.get(&id).is_some_and(|existing| {
                    user.last_picture_update > 0
                        && existing.last_picture_update != user.last_picture_update
                });
                if picture_updated {
                    server_cache.avatars.remove(&id);
                }
                if is_active && let Some(sidebar) = self.sidebar_data.as_mut() {
                    sidebar.users_by_id.insert(id.clone(), user.clone());
                }
                server_cache.users_by_id.insert(id.clone(), user);
                user_ids_to_load.push(id);
            }
        }
        if is_active {
            for id in user_ids_to_load {
                self.ensure_avatar_loaded_for_server(server_id, &id, cx);
            }
        }
    }

    fn ensure_user_statuses_loaded<'a>(
        &mut self,
        user_ids: impl IntoIterator<Item = &'a str>,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let empty_statuses = HashMap::new();
        let known_statuses = self
            .sidebar_data
            .as_ref()
            .map(|d| &d.statuses_by_user_id)
            .unwrap_or(&empty_statuses);
        let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
        let missing = mattermost::collect_missing_status_user_ids(
            user_ids,
            known_statuses,
            &server_cache.in_flight_status_fetches,
        );
        if missing.is_empty() {
            return;
        }
        for id in &missing {
            server_cache.in_flight_status_fetches.insert(id.clone());
        }
        cx.spawn(async move |this, cx| {
            let fetch_ids = missing.clone();
            let result = cx
                .background_executor()
                .spawn(async move { mm.users().statuses(&fetch_ids) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(server_cache) = this.workspace_caches.get_mut(&server_id) {
                    for id in &missing {
                        server_cache.in_flight_status_fetches.remove(id);
                    }
                }
                if this.server_runtime.active_server_id().as_ref() != Some(&server_id) {
                    return;
                }
                if let Ok(statuses) = result
                    && let Some(sidebar) = this.sidebar_data.as_mut()
                {
                    let mut changed = false;
                    for st in statuses {
                        let prev = sidebar
                            .statuses_by_user_id
                            .insert(st.user_id, st.status.clone());
                        if prev.as_deref() != Some(st.status.as_str()) {
                            changed = true;
                        }
                    }
                    if changed {
                        this.rebuild_active_timeline(true, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn display_settings(&self) -> settings::DisplaySettings {
        let default_tz = mattermost::UserTimezone::default();
        let user_tz = self
            .session
            .as_ref()
            .map(|s| &s.user.timezone)
            .unwrap_or(&default_tz);
        settings::DisplaySettings::resolve(
            &self.preferences,
            user_tz,
            &self.server_client_config,
            &self.client_license,
        )
    }

    pub(crate) fn sidebar_settings(&self) -> settings::SidebarSettings {
        settings::SidebarSettings::resolve(&self.preferences, &self.server_client_config)
    }

    pub(crate) fn advanced_settings(&self) -> settings::AdvancedSettings {
        settings::AdvancedSettings::resolve_with_config(
            &self.preferences,
            &self.server_client_config,
            self.session.as_ref().map(|s| &s.user),
        )
    }

    pub(crate) fn notification_settings(&self) -> settings::NotificationSettings {
        let crt_enabled = self.display_settings().collapsed_reply_threads;
        let default_props = HashMap::new();
        let notify_props = self
            .session
            .as_ref()
            .map(|s| &s.user.notify_props)
            .unwrap_or(&default_props);
        settings::NotificationSettings::resolve(
            notify_props,
            &self.preferences,
            &self.server_client_config,
            crt_enabled,
        )
    }

    fn sync_preferences_to_workspace(&mut self, cx: &mut Context<Self>) {
        if let Some(sidebar) = self.sidebar_data.as_mut() {
            sidebar.preferences = self.preferences.clone();
        }
        if self.sidebar_settings().show_unread_section {
            self.unread_only = false;
        }
        let send_mode = self.advanced_settings().send_on_ctrl_enter;
        if let Some(views) = self.main_views.as_mut() {
            views.channel_composer.sync_submit_on_enter(send_mode, cx);
            views.thread_composer.sync_submit_on_enter(send_mode, cx);
        }
        self.sync_active_runtime_state();
        self.rebuild_active_timeline(true, cx);
        cx.notify();
    }

    fn resolve_selected_channel_item(
        &self,
        channel_id: &str,
    ) -> Option<mattermost::SidebarChannelItem> {
        let session = self.session.as_ref()?;
        let data = self.sidebar_data.as_ref()?;
        let display = self.display_settings();
        let sections = build_sidebar_sections_with_display(
            data,
            &session.user,
            Some(channel_id),
            "",
            false,
            display.collapsed_reply_threads,
            display.teammate_name_display.as_str(),
        );
        sections
            .into_iter()
            .flat_map(|s| s.items.into_iter())
            .find(|item| item.channel.id == channel_id)
    }

    fn rebuild_active_timeline(&mut self, preserve_anchor: bool, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let Some(channel_id) = self.selected_channel_id.clone() else {
            if let Some(cache) = self.workspace_caches.get_mut(&server_id) {
                cache.active_timeline = Arc::new(Vec::new());
            }
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };
        let Some(session) = self.session.as_ref() else {
            if let Some(cache) = self.workspace_caches.get_mut(&server_id) {
                cache.active_timeline = Arc::new(Vec::new());
            }
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };
        let Some(item) = self.resolve_selected_channel_item(&channel_id) else {
            if let Some(cache) = self.workspace_caches.get_mut(&server_id) {
                cache.active_timeline = Arc::new(Vec::new());
            }
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };
        let Some(server_cache) = self.workspace_caches.get(&server_id) else {
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };
        let Some(cache) = server_cache.chat_caches.get(&channel_id) else {
            if let Some(server_cache) = self.workspace_caches.get_mut(&server_id) {
                server_cache.active_timeline = Arc::new(Vec::new());
            }
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };

        let prev_offset = self.message_scroller.read(cx).logical_scroll_top();
        let anchor_post_id = if preserve_anchor {
            server_cache
                .active_timeline
                .get(prev_offset.item_ix)
                .and_then(|row| row.post_id().map(str::to_string))
        } else {
            None
        };

        let display = self.display_settings();
        let advanced = self.advanced_settings();
        let tz = &display.timezone;
        let today = jiff::Timestamp::now().to_zoned_datetime(tz.clone()).date();
        let empty_statuses = HashMap::new();
        let statuses_by_user_id = self
            .sidebar_data
            .as_ref()
            .map(|d| &d.statuses_by_user_id)
            .unwrap_or(&empty_statuses);
        let new_rows = chat::build_timeline_rows_with_settings(
            cache,
            &item,
            &server_cache.users_by_id,
            &session.user,
            &display,
            &advanced,
            statuses_by_user_id,
            tz,
            today,
        );
        let unread_scroll_target = if !preserve_anchor {
            let unread_scroll_position = self.advanced_settings().unread_scroll_position;
            chat::resolve_unread_scroll_target(&new_rows, cache, unread_scroll_position)
        } else {
            chat::UnreadScrollTarget::Bottom
        };
        let new_len = new_rows.len();
        let timeline = Arc::new(new_rows);
        if let Some(server_cache) = self.workspace_caches.get_mut(&server_id) {
            server_cache.active_timeline = timeline.clone();
        }

        let focus_target_idx = self
            .pending_focus_post_id
            .as_deref()
            .and_then(|pid| timeline.iter().position(|r| r.post_id() == Some(pid)));
        let tab_scroll_restore = self
            .pending_tab_scroll_offset
            .as_ref()
            .filter(|(ch_id, _)| ch_id == &channel_id)
            .map(|(_, offset)| *offset);

        if let Some(target_idx) = focus_target_idx
            && let Some(pid) = self.pending_focus_post_id.take()
        {
            self.message_scroller.update(cx, |s, cx| {
                s.reset(new_len, cx);
                s.scroll_to_item(target_idx, cx);
            });
            self.trigger_post_highlight(pid, cx);
        } else if let Some(offset) = tab_scroll_restore
            && new_len > 0
        {
            self.pending_tab_scroll_offset = None;
            let clamped_ix = offset.item_ix.min(new_len.saturating_sub(1));
            self.message_scroller.update(cx, |s, cx| {
                s.reset(new_len, cx);
                s.scroll_to_offset(
                    ListOffset {
                        item_ix: clamped_ix,
                        offset_in_item: px(offset.offset_in_item_px()),
                    },
                    cx,
                );
            });
        } else if let Some(anchor_id) = anchor_post_id
            && let Some(new_idx) = timeline
                .iter()
                .position(|r| r.post_id() == Some(anchor_id.as_str()))
        {
            self.message_scroller.update(cx, |s, cx| {
                s.reset(new_len, cx);
                s.scroll_to_offset(
                    ListOffset {
                        item_ix: new_idx,
                        offset_in_item: prev_offset.offset_in_item,
                    },
                    cx,
                );
            });
        } else if !preserve_anchor
            && let chat::UnreadScrollTarget::Row(target_idx) = unread_scroll_target
        {
            self.message_scroller.update(cx, |s, cx| {
                s.reset(new_len, cx);
                s.scroll_to_item(target_idx, cx);
            });
        } else {
            self.message_scroller.update(cx, |s, cx| {
                s.reset(new_len, cx);
            });
        }

        let timeline_images: Vec<(String, bool)> = timeline
            .iter()
            .filter_map(|row| match row {
                chat::TimelineRow::Post { files, .. } => Some(files.iter()),
                _ => None,
            })
            .flatten()
            .filter(|f| mattermost::is_image_file(f))
            .map(|f| (f.id.clone(), f.has_preview_image))
            .collect();
        self.ensure_expanded_image_previews(timeline_images, cx);
    }

    pub(crate) fn select_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let prev_channel_id = self.selected_channel_id.clone();
        self.selected_channel_id = Some(channel_id.clone());
        self.apply_rhs_transition(search::RhsAction::SwitchChannel, None, cx);

        // Capture last_viewed_at before optimistically clearing unread counts so the
        // "New Messages" separator can be placed at the right boundary.
        let crt = self.display_settings().collapsed_reply_threads;
        let (is_unread, last_viewed_at) = self
            .sidebar_data
            .as_ref()
            .and_then(|data| {
                let channel = data.channels.iter().find(|c| c.id == channel_id)?;
                let member = data.members_by_channel.get(&channel_id)?;
                let unread = if crt {
                    channel.total_msg_count_root > member.msg_count_root
                        || member.mention_count_root > 0
                } else {
                    channel.total_msg_count > member.msg_count || member.mention_count > 0
                };
                Some((unread, member.last_viewed_at))
            })
            .unwrap_or((false, 0));

        {
            let unread_scroll_position = self.advanced_settings().unread_scroll_position;
            if let Some(server_cache) = self.ensure_active_cache_mut() {
                let cache = server_cache
                    .chat_caches
                    .entry(channel_id.clone())
                    .or_default();
                if !is_unread
                    || unread_scroll_position == settings::UnreadScrollPosition::StartFromNewest
                {
                    cache.initial_last_viewed_at = 0;
                } else if cache.initial_last_viewed_at == 0 && last_viewed_at > 0 {
                    cache.initial_last_viewed_at = last_viewed_at;
                }
            }
        }

        // Optimistically clear unread/mention badges in the sidebar.
        if let Some(data) = self.sidebar_data.as_mut() {
            mattermost::mark_channels_read_optimistically(data, std::slice::from_ref(&channel_id));
        }

        self.sync_active_tab_from_state();
        self.sync_tab_unreads_from_sidebar();
        self.rebuild_active_timeline(false, cx);
        self.load_channel_posts(channel_id.clone(), None, true, cx);

        if let Some(mm) = self.server_session() {
            cx.background_executor()
                .spawn(async move {
                    let _ = mm
                        .channels()
                        .mark_viewed(&channel_id, prev_channel_id.as_deref());
                })
                .detach();
        }
        cx.notify();
    }

    /// Optimistically marks all channels in the Unreads Category as read and dispatches
    /// `POST /api/v4/channels/members/me/view` for each in the background, refreshing
    /// the sidebar from the server if any request fails.
    pub(crate) fn mark_all_unreads_read(
        &mut self,
        channel_ids: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if channel_ids.is_empty() || !self.filter_query.trim().is_empty() {
            return;
        }

        if let Some(data) = self.sidebar_data.as_mut() {
            mattermost::mark_channels_read_optimistically(data, &channel_ids);
        }
        self.sync_tab_unreads_from_sidebar();
        cx.notify();

        let Some(mm) = self.server_session() else {
            return;
        };

        cx.spawn(async move |this, cx| {
            let any_failed = cx
                .background_executor()
                .spawn(async move {
                    let mut failed = false;
                    for channel_id in &channel_ids {
                        if mm.channels().mark_viewed(channel_id, None).is_err() {
                            failed = true;
                        }
                    }
                    failed
                })
                .await;

            if any_failed {
                let _ = this.update(cx, |this, cx| {
                    this.refresh_sidebar(cx);
                });
            }
        })
        .detach();
    }

    fn load_channel_posts(
        &mut self,
        channel_id: String,
        before_post_id: Option<String>,
        include_stats: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };

        let is_older_page = before_post_id.is_some();
        {
            let server_cache = self.workspace_caches.entry(server_id.clone()).or_default();
            let cache = server_cache
                .chat_caches
                .entry(channel_id.clone())
                .or_default();
            if is_older_page {
                if cache.is_loading_older {
                    return;
                }
                cache.is_loading_older = true;
            } else {
                cache.is_loading = true;
            }
            cache.error = None;
        }
        if is_older_page && self.selected_channel_id.as_deref() == Some(channel_id.as_str()) {
            self.rebuild_active_timeline(true, cx);
        }
        cx.notify();

        let known_user_ids = self.known_active_user_ids();
        let gm_usernames_to_resolve: Vec<String> = self
            .sidebar_data
            .as_ref()
            .and_then(|data| data.channels.iter().find(|c| c.id == channel_id))
            .filter(|c| c.channel_type == "G")
            .map(|c| {
                let known_usernames: HashSet<&str> = self
                    .workspace_caches
                    .get(&server_id)
                    .into_iter()
                    .flat_map(|sc| sc.users_by_id.values())
                    .map(|u| u.username.as_str())
                    .collect();
                c.display_name
                    .split(", ")
                    .map(str::trim)
                    .filter(|u| !u.is_empty() && !known_usernames.contains(*u))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        cx.spawn(async move |this, cx| {
            let ch_id = channel_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let query = mattermost::ChannelPostsQuery::new(&ch_id, &known_user_ids)
                        .before(before_post_id.as_deref())
                        .per_page(60)
                        .resolve_gm_usernames(&gm_usernames_to_resolve)
                        .with_stats(include_stats);
                    mm.channels().posts(&query)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if !this.workspace_caches.contains_key(&server_id) {
                    return;
                }
                let is_active = this.server_runtime.active_server_id().as_ref() == Some(&server_id);
                match result {
                    Ok(mut payload) => {
                        let users = std::mem::take(&mut payload.users);
                        this.merge_users_for_server(&server_id, users, cx);
                        if is_active {
                            this.ensure_post_authors_statuses_loaded(&payload.post_list.posts, cx);
                        }
                        if let Some(server_cache) = this.workspace_caches.get_mut(&server_id) {
                            let cache = server_cache
                                .chat_caches
                                .entry(channel_id.clone())
                                .or_default();
                            if is_older_page {
                                cache.is_loading_older = false;
                            } else {
                                cache.is_loading = false;
                            }
                            chat::merge_posts_into_cache(cache, payload, is_older_page);
                        }
                    }
                    Err(err) => {
                        if let Some(server_cache) = this.workspace_caches.get_mut(&server_id) {
                            let cache = server_cache
                                .chat_caches
                                .entry(channel_id.clone())
                                .or_default();
                            if is_older_page {
                                cache.is_loading_older = false;
                            } else {
                                cache.is_loading = false;
                            }
                            cache.error = Some(err.to_string().into());
                        }
                    }
                }

                if is_active && this.selected_channel_id.as_deref() == Some(channel_id.as_str()) {
                    this.rebuild_active_timeline(is_older_page, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_active_channel(&mut self, cx: &mut Context<Self>) {
        if let Some(channel_id) = self.selected_channel_id.clone() {
            self.load_channel_posts(channel_id, None, true, cx);
        }
    }

    pub(crate) fn load_older_posts(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let Some(cache) = self
            .active_cache()
            .and_then(|c| c.chat_caches.get(&channel_id))
        else {
            return;
        };
        if cache.is_loading_older || !cache.has_older {
            return;
        }
        let Some(oldest_id) = cache.oldest_post_id.clone() else {
            return;
        };
        self.load_channel_posts(channel_id, Some(oldest_id), false, cx);
    }

    pub(crate) fn open_thread(
        &mut self,
        root_post_id: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(channel_id) = self.selected_channel_id.clone() else {
            return;
        };
        self.open_thread_in_channel(channel_id, root_post_id, window, cx);
    }

    pub(crate) fn open_thread_in_channel(
        &mut self,
        channel_id: String,
        root_post_id: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };

        let mut initial_posts = HashMap::new();
        let mut initial_order = Vec::new();
        if let Some(cache) = self
            .workspace_caches
            .get(&server_id)
            .and_then(|c| c.chat_caches.get(&channel_id))
            && let Some(root) = cache.posts_by_id.get(&root_post_id)
        {
            initial_posts.insert(root.id.clone(), root.clone());
            initial_order.push(root.id.clone());
        }

        self.apply_rhs_transition(search::RhsAction::OpenThread, None, cx);
        self.search.dropdown_open = false;
        self.workspace_caches
            .entry(server_id.clone())
            .or_default()
            .active_thread = Some(chat::ActiveThreadState {
            channel_id: channel_id.clone(),
            root_post_id: root_post_id.clone(),
            posts_by_id: initial_posts,
            chronological_ids: initial_order,
            is_loading: true,
            error: None,
        });
        if let Some(window) = window {
            self.views()
                .thread_composer
                .input
                .update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();

        let known_user_ids = self.known_active_user_ids();
        cx.spawn(async move |this, cx| {
            let root_id = root_post_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { mm.posts().thread(&root_id, &known_user_ids) })
                .await;

            let _ = this.update(cx, |this, cx| {
                if !this.workspace_caches.contains_key(&server_id) {
                    return;
                }
                let is_active = this.server_runtime.active_server_id().as_ref() == Some(&server_id);
                match result {
                    Ok(mut payload) => {
                        let users = std::mem::take(&mut payload.users);
                        this.merge_users_for_server(&server_id, users, cx);
                        if is_active {
                            this.ensure_post_authors_statuses_loaded(&payload.post_list.posts, cx);
                        }
                        let reply_count = payload
                            .post_list
                            .posts
                            .values()
                            .filter(|p| p.id != root_post_id && p.delete_at == 0)
                            .count() as i64;
                        let mut rebuild_timeline = false;
                        if let Some(server_cache) = this.workspace_caches.get_mut(&server_id) {
                            if let Some(cache) = server_cache.chat_caches.get_mut(&channel_id)
                                && let Some(root) = cache.posts_by_id.get_mut(&root_post_id)
                                && root.reply_count != reply_count
                            {
                                root.reply_count = reply_count;
                                rebuild_timeline = is_active
                                    && this.selected_channel_id.as_deref()
                                        == Some(channel_id.as_str());
                            }
                            if let Some(thread) = server_cache.active_thread.as_mut()
                                && thread.root_post_id == root_post_id
                            {
                                thread.is_loading = false;
                                thread.error = None;
                                thread.posts_by_id = payload.post_list.posts;
                                let mut ids: Vec<String> =
                                    thread.posts_by_id.keys().cloned().collect();
                                ids.sort_by(|a, b| {
                                    let pa = &thread.posts_by_id[a];
                                    let pb = &thread.posts_by_id[b];
                                    pa.create_at.cmp(&pb.create_at).then_with(|| a.cmp(b))
                                });
                                thread.chronological_ids = ids;
                            }
                        }
                        if rebuild_timeline {
                            this.rebuild_active_timeline(false, cx);
                        }
                        if is_active {
                            this.thread_scroller.scroll_to_bottom();
                            this.ensure_active_thread_image_previews(cx);
                        }
                    }
                    Err(err) => {
                        if let Some(server_cache) = this.workspace_caches.get_mut(&server_id)
                            && let Some(thread) = server_cache.active_thread.as_mut()
                            && thread.root_post_id == root_post_id
                        {
                            thread.is_loading = false;
                            thread.error = Some(err.to_string().into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn close_thread(&mut self, cx: &mut Context<Self>) {
        self.apply_rhs_transition(search::RhsAction::Close, None, cx);
        cx.notify();
    }

    pub(crate) fn scroll_chat_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.message_scroller
            .update(cx, |s, cx| s.scroll_to_end(cx));
    }

    fn load_custom_emojis(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.custom_emojis() })
                .await;
            if let Ok(emojis) = result {
                let _ = this.update(cx, |this, cx| {
                    this.custom_emojis = emojis;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn composer_for(&self, target: &composer::ComposerTarget) -> &composer::ComposerState {
        if target.is_thread() {
            &self.views().thread_composer
        } else {
            &self.views().channel_composer
        }
    }

    fn composer_for_mut(
        &mut self,
        target: &composer::ComposerTarget,
    ) -> &mut composer::ComposerState {
        if target.is_thread() {
            &mut self.views_mut().thread_composer
        } else {
            &mut self.views_mut().channel_composer
        }
    }

    fn handle_composer_input_event(
        &mut self,
        target: composer::ComposerTarget,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.advanced_settings().send_on_ctrl_enter;
        match event {
            InputEvent::PressEnter { secondary, shift } => {
                let key = if *shift {
                    composer::ComposerEnterKey::ShiftEnter
                } else if *secondary {
                    composer::ComposerEnterKey::CtrlOrCmdEnter
                } else {
                    composer::ComposerEnterKey::Enter
                };
                let (text, cursor) = {
                    let state = self.composer_for(&target).input.read(cx);
                    (state.value().to_string(), state.cursor())
                };
                match composer::resolve_composer_key_action(&text, cursor, key, mode) {
                    composer::ComposerKeyDecision::Submit { updated_text } => {
                        if let Some(updated) = updated_text {
                            self.composer_for_mut(&target)
                                .input
                                .update(cx, |state, cx| {
                                    state.set_value(updated, window, cx);
                                });
                        }
                        self.send_composer_message(target, window, cx);
                    }
                    composer::ComposerKeyDecision::InsertNewline { continue_list } => {
                        if continue_list {
                            self.composer_for_mut(&target)
                                .handle_shift_enter(window, cx);
                            cx.notify();
                        }
                    }
                }
            }
            InputEvent::Change => {
                self.composer_for_mut(&target)
                    .sync_submit_on_enter(mode, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_channel_composer_event(
        &mut self,
        _state: &Entity<gpui_kit::component::input::TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(channel_id) = self.selected_channel_id.clone() {
            let target = composer::ComposerTarget::Channel {
                channel_id: channel_id.clone(),
            };
            self.handle_composer_input_event(target.clone(), event, window, cx);
            if matches!(event, InputEvent::Change)
                && let Some(server_id) = self.server_runtime.active_server_id()
            {
                let key = target.draft_key();
                let draft = self.views().channel_composer.to_draft(cx);
                self.server_runtime
                    .save_draft(&server_id, key.clone(), draft.clone());
                self.composer_drafts.insert(key.clone(), draft.clone());
                let matching: Vec<(AnyWindowHandle, Entity<popout::PopoutWindowApp>)> = self
                    .popout_handles
                    .iter()
                    .filter_map(|(vid, pair)| {
                        let snap = self.server_runtime.popout_snapshot(vid)?;
                        (snap.server_id == server_id
                            && matches!(
                                &snap.target,
                                servers::PopoutTarget::Channel { channel_id: cid, .. }
                                if cid == &channel_id
                            ))
                        .then_some(pair.clone())
                    })
                    .collect();
                if !matching.is_empty() {
                    cx.defer(move |cx| {
                        for (handle, ent) in matching {
                            let d = draft.clone();
                            let k = key.clone();
                            let _ = handle.update(cx, |_, window, cx| {
                                let _ = ent.update(cx, |p, cx| {
                                    p.apply_shared_draft(&k, Some(d), window, cx);
                                });
                            });
                        }
                    });
                }
            }
        } else if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    }

    fn on_thread_composer_event(
        &mut self,
        _state: &Entity<gpui_kit::component::input::TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(thread) = self.active_cache().and_then(|c| c.active_thread.as_ref()) {
            let target = composer::ComposerTarget::Thread {
                channel_id: thread.channel_id.clone(),
                root_id: thread.root_post_id.clone(),
            };
            self.handle_composer_input_event(target.clone(), event, window, cx);
            if matches!(event, InputEvent::Change)
                && let Some(server_id) = self.server_runtime.active_server_id()
            {
                let key = target.draft_key();
                let draft = self.views().thread_composer.to_draft(cx);
                self.server_runtime
                    .save_draft(&server_id, key.clone(), draft.clone());
                self.composer_drafts.insert(key.clone(), draft.clone());
                let root_id = target.root_id().map(str::to_string);
                if let Some(root_id) = root_id {
                    let matching: Vec<(AnyWindowHandle, Entity<popout::PopoutWindowApp>)> = self
                        .popout_handles
                        .iter()
                        .filter_map(|(vid, pair)| {
                            let snap = self.server_runtime.popout_snapshot(vid)?;
                            (snap.server_id == server_id
                                && snap.target.thread_root_id() == Some(root_id.as_str()))
                            .then_some(pair.clone())
                        })
                        .collect();
                    if !matching.is_empty() {
                        cx.defer(move |cx| {
                            for (handle, ent) in matching {
                                let d = draft.clone();
                                let k = key.clone();
                                let _ = handle.update(cx, |_, window, cx| {
                                    let _ = ent.update(cx, |p, cx| {
                                        p.apply_shared_draft(&k, Some(d), window, cx);
                                    });
                                });
                            }
                        });
                    }
                }
            }
        } else if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    }

    fn on_channel_emoji_query_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.views_mut().channel_composer.emoji_query = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_thread_emoji_query_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.views_mut().thread_composer.emoji_query = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_channel_gif_query_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            let query = state.read(cx).value().to_string();
            self.update_gif_query(false, query, cx);
        }
    }

    fn on_thread_gif_query_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            let query = state.read(cx).value().to_string();
            self.update_gif_query(true, query, cx);
        }
    }

    fn on_post_emoji_query_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.post_emoji_query = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_forward_filter_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.forward_channel_filter = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_timezone_search_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.timezone_search_query = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_auto_responder_message_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && let Some(modal) = self.user_settings_modal.as_mut()
            && let Some(settings::NotificationSectionDraft::AutomaticReplies { message, .. }) =
                modal.notification_draft.as_mut()
        {
            *message = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_custom_status_text_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && let Some(modal) = self.custom_status_modal.as_mut()
        {
            let raw = state.read(cx).value().to_string();
            let truncated = custom_status::truncate_to_char_limit(
                &raw,
                custom_status::CUSTOM_STATUS_TEXT_LIMIT,
            );
            if truncated != raw {
                state.update(cx, |input, cx| {
                    input.set_value(truncated.clone(), window, cx);
                });
            }
            modal.set_text(&truncated);
            cx.notify();
        }
    }

    fn on_custom_status_emoji_query_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && let Some(modal) = self.custom_status_modal.as_mut()
        {
            modal.emoji_query = state.read(cx).value().to_string();
            cx.notify();
        }
    }

    fn on_custom_status_date_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && let Some(modal) = self.custom_status_modal.as_mut()
        {
            modal.custom_date = state.read(cx).value().to_string();
            modal.error = None;
            cx.notify();
        }
    }

    fn on_custom_status_time_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && let Some(modal) = self.custom_status_modal.as_mut()
        {
            modal.custom_time = state.read(cx).value().to_string();
            modal.error = None;
            cx.notify();
        }
    }

    fn on_profile_input_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. }) {
            let is_password_editor = self.profile_modal.as_ref().is_some_and(|m| {
                m.active_tab == profile::ProfileTab::Security
                    && m.expanded_security_section == Some(profile::SecuritySection::Password)
            });
            if is_password_editor
                && (state == &self.views().profile_current_password_input
                    || state == &self.views().profile_new_password_input
                    || state == &self.views().profile_confirm_password_input)
            {
                self.save_password_change(window, cx);
            }
            return;
        }
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let Some(views) = self.main_views.as_ref() else {
            return;
        };
        let field = if state == &views.profile_first_name_input {
            0
        } else if state == &views.profile_last_name_input {
            1
        } else if state == &views.profile_username_input {
            2
        } else if state == &views.profile_nickname_input {
            3
        } else if state == &views.profile_position_input {
            4
        } else if state == &views.profile_email_input {
            5
        } else if state == &views.profile_current_password_input {
            6
        } else if state == &views.profile_new_password_input {
            7
        } else if state == &views.profile_confirm_password_input {
            8
        } else {
            return;
        };
        let Some(modal) = self.profile_modal.as_mut() else {
            return;
        };
        let value = state.read(cx).value().to_string();
        match field {
            0 => modal.draft.first_name = value,
            1 => modal.draft.last_name = value,
            2 => modal.draft.username = value,
            3 => modal.draft.nickname = value,
            4 => modal.draft.position = value,
            5 => modal.draft.email = value,
            6 => modal.password_draft.current_password = value,
            7 => modal.password_draft.new_password = value,
            8 => modal.password_draft.confirm_password = value,
            _ => unreachable!(),
        }
        cx.notify();
    }

    fn update_gif_query(&mut self, is_thread: bool, query: String, cx: &mut Context<Self>) {
        {
            let comp = if is_thread {
                &mut self.views_mut().thread_composer
            } else {
                &mut self.views_mut().channel_composer
            };
            comp.gif_query = query.clone();
            comp.gif_error = None;
            if !composer::has_giphy_api_key() {
                comp.gif_results = composer::filter_curated_gifs(&query);
                cx.notify();
                return;
            }
            comp.gif_loading = true;
        }
        cx.notify();

        let expected_query = query.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { composer::search_gifs(&query) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(views) = this.main_views.as_mut() else {
                    return;
                };
                let comp = if is_thread {
                    &mut views.thread_composer
                } else {
                    &mut views.channel_composer
                };
                if comp.gif_query != expected_query {
                    return;
                }
                comp.gif_loading = false;
                match result {
                    Ok(items) => {
                        comp.gif_results = items;
                        comp.gif_error = None;
                    }
                    Err(err) => {
                        comp.gif_results = composer::filter_curated_gifs(&expected_query);
                        comp.gif_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_composer_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active_server_id = self.server_runtime.active_server_id();
        let next_channel_key = self
            .selected_channel_id
            .as_ref()
            .map(|id| format!("channel:{id}"));
        if self.channel_composer_key != next_channel_key {
            if let Some(prev_key) = self.channel_composer_key.take() {
                let draft = self.views().channel_composer.to_draft(cx);
                if let Some(sid) = active_server_id.as_ref() {
                    self.server_runtime
                        .save_draft(sid, prev_key.clone(), draft.clone());
                }
                self.composer_drafts.insert(prev_key, draft);
            }
            if let Some(new_key) = next_channel_key.clone() {
                let draft = self.composer_drafts.remove(&new_key).or_else(|| {
                    active_server_id
                        .as_ref()
                        .and_then(|sid| self.server_runtime.server_drafts(sid).remove(&new_key))
                });
                self.views_mut()
                    .channel_composer
                    .apply_draft(draft, window, cx);
                self.channel_composer_key = Some(new_key);
            }
        }

        let next_thread_key = self
            .active_thread_root_id()
            .map(|root_id| format!("thread:{root_id}"));
        if self.thread_composer_key != next_thread_key {
            if let Some(prev_key) = self.thread_composer_key.take() {
                let draft = self.views().thread_composer.to_draft(cx);
                if let Some(sid) = active_server_id.as_ref() {
                    self.server_runtime
                        .save_draft(sid, prev_key.clone(), draft.clone());
                }
                self.composer_drafts.insert(prev_key, draft);
            }
            if let Some(new_key) = next_thread_key.clone() {
                let draft = self.composer_drafts.remove(&new_key).or_else(|| {
                    active_server_id
                        .as_ref()
                        .and_then(|sid| self.server_runtime.server_drafts(sid).remove(&new_key))
                });
                self.views_mut()
                    .thread_composer
                    .apply_draft(draft, window, cx);
                self.thread_composer_key = Some(new_key);
            }
        }
    }

    fn flush_composer_drafts_to_runtime(&mut self, _window: &Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        if let Some(views) = self.main_views.as_ref() {
            if let Some(key) = self.channel_composer_key.clone() {
                let draft = views.channel_composer.to_draft(cx);
                self.composer_drafts.insert(key.clone(), draft.clone());
                self.server_runtime.save_draft(&server_id, key, draft);
            }
            if let Some(key) = self.thread_composer_key.clone() {
                let draft = views.thread_composer.to_draft(cx);
                self.composer_drafts.insert(key.clone(), draft.clone());
                self.server_runtime.save_draft(&server_id, key, draft);
            }
        }
        for (k, v) in &self.composer_drafts {
            self.server_runtime
                .save_draft(&server_id, k.clone(), v.clone());
        }
    }

    pub(crate) fn toggle_composer_formatting(
        &mut self,
        target: &composer::ComposerTarget,
        cx: &mut Context<Self>,
    ) {
        let comp = self.composer_for_mut(target);
        comp.show_formatting = !comp.show_formatting;
        cx.notify();
    }

    pub(crate) fn apply_composer_format(
        &mut self,
        target: &composer::ComposerTarget,
        action: composer::FormatAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let comp = self.composer_for_mut(target);
        comp.apply_format(action, window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_composer_popover(
        &mut self,
        target: &composer::ComposerTarget,
        popover: composer::ComposerPopover,
        cx: &mut Context<Self>,
    ) {
        let is_thread = target.is_thread();
        let comp = self.composer_for_mut(target);
        let opening_gif = match (comp.active_popover, popover) {
            (Some(curr), next) if curr == next => {
                comp.active_popover = None;
                false
            }
            _ => {
                comp.active_popover = Some(popover);
                matches!(
                    popover,
                    composer::ComposerPopover::EmojiGif(composer::PickerTab::Gif)
                )
            }
        };
        let query = comp.gif_query.clone();
        cx.notify();
        if opening_gif && composer::has_giphy_api_key() {
            self.update_gif_query(is_thread, query, cx);
        }
    }

    pub(crate) fn close_composer_popover(
        &mut self,
        target: &composer::ComposerTarget,
        cx: &mut Context<Self>,
    ) {
        self.composer_for_mut(target).active_popover = None;
        cx.notify();
    }

    pub(crate) fn set_composer_picker_tab(
        &mut self,
        target: &composer::ComposerTarget,
        tab: composer::PickerTab,
        cx: &mut Context<Self>,
    ) {
        let is_thread = target.is_thread();
        let comp = self.composer_for_mut(target);
        comp.active_popover = Some(composer::ComposerPopover::EmojiGif(tab));
        let query = comp.gif_query.clone();
        cx.notify();
        if tab == composer::PickerTab::Gif && composer::has_giphy_api_key() {
            self.update_gif_query(is_thread, query, cx);
        }
    }

    pub(crate) fn set_composer_priority(
        &mut self,
        target: &composer::ComposerTarget,
        level: composer::MessagePriorityLevel,
        cx: &mut Context<Self>,
    ) {
        let comp = self.composer_for_mut(target);
        comp.priority.level = level;
        if level == composer::MessagePriorityLevel::Standard {
            comp.priority.requested_ack = false;
            comp.priority.persistent_notifications = false;
        } else if level != composer::MessagePriorityLevel::Urgent {
            comp.priority.persistent_notifications = false;
        }
        cx.notify();
    }

    pub(crate) fn toggle_composer_ack(
        &mut self,
        target: &composer::ComposerTarget,
        cx: &mut Context<Self>,
    ) {
        let comp = self.composer_for_mut(target);
        comp.priority.requested_ack = !comp.priority.requested_ack;
        cx.notify();
    }

    pub(crate) fn toggle_composer_persistent(
        &mut self,
        target: &composer::ComposerTarget,
        cx: &mut Context<Self>,
    ) {
        let comp = self.composer_for_mut(target);
        comp.priority.persistent_notifications = !comp.priority.persistent_notifications;
        cx.notify();
    }

    pub(crate) fn reset_composer_priority(
        &mut self,
        target: &composer::ComposerTarget,
        cx: &mut Context<Self>,
    ) {
        self.composer_for_mut(target).priority.reset();
        cx.notify();
    }

    pub(crate) fn set_emoji_category(
        &mut self,
        target: &composer::ComposerTarget,
        category: Option<composer::EmojiCategory>,
        cx: &mut Context<Self>,
    ) {
        self.composer_for_mut(target).emoji_category = category;
        cx.notify();
    }

    pub(crate) fn insert_composer_emoji(
        &mut self,
        target: &composer::ComposerTarget,
        glyph: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let comp = self.composer_for_mut(target);
        comp.insert_text_at_cursor(&format!("{glyph} "), window, cx);
        comp.active_popover = None;
        cx.notify();
    }

    pub(crate) fn insert_composer_gif(
        &mut self,
        target: &composer::ComposerTarget,
        title: &str,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snippet = format!("![{title}]({url}) ");
        let comp = self.composer_for_mut(target);
        comp.insert_text_at_cursor(&snippet, window, cx);
        comp.active_popover = None;
        cx.notify();
    }

    pub(crate) fn insert_composer_gif_url(
        &mut self,
        target: &composer::ComposerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw_url = self
            .composer_for(target)
            .gif_url_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if raw_url.is_empty() {
            return;
        }
        let snippet = format!("![GIF]({raw_url}) ");
        let comp = self.composer_for_mut(target);
        comp.gif_url_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        comp.insert_text_at_cursor(&snippet, window, cx);
        comp.active_popover = None;
        cx.notify();
    }

    pub(crate) fn remove_composer_attachment(
        &mut self,
        target: &composer::ComposerTarget,
        local_id: u64,
        cx: &mut Context<Self>,
    ) {
        self.composer_for_mut(target)
            .attachments
            .retain(|a| a.local_id != local_id);
        cx.notify();
    }

    pub(crate) fn dismiss_composer_error(
        &mut self,
        target: &composer::ComposerTarget,
        cx: &mut Context<Self>,
    ) {
        self.composer_for_mut(target).error = None;
        cx.notify();
    }

    pub(crate) fn pick_and_upload_files(
        &mut self,
        target: composer::ComposerTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach files".into()),
        });

        let channel_id = target.channel_id().to_string();
        let is_thread = target.is_thread();
        let target_key = target.draft_key();

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            for path in paths {
                let filename = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("attachment")
                    .to_string();
                let bytes_res = std::fs::read(&path);
                let size_bytes = bytes_res.as_ref().map(|b| b.len() as u64).unwrap_or(0);

                let local_id = {
                    let mut allocated = None;
                    let _ = this.update(cx, |this, cx| {
                        let current_key = if is_thread {
                            this.thread_composer_key.as_deref()
                        } else {
                            this.channel_composer_key.as_deref()
                        };
                        if current_key != Some(target_key.as_str()) {
                            return;
                        }
                        let Some(views) = this.main_views.as_mut() else {
                            return;
                        };
                        let comp = if is_thread {
                            &mut views.thread_composer
                        } else {
                            &mut views.channel_composer
                        };
                        let id = comp.alloc_attachment_id();
                        let status = match &bytes_res {
                            Ok(_) => composer::AttachmentStatus::Uploading,
                            Err(err) => composer::AttachmentStatus::Failed(err.to_string()),
                        };
                        comp.attachments.push(composer::PendingAttachment {
                            local_id: id,
                            filename: filename.clone(),
                            size_bytes,
                            status,
                        });
                        allocated = Some(id);
                        cx.notify();
                    });
                    allocated
                };

                let (Some(local_id), Ok(bytes)) = (local_id, bytes_res) else {
                    continue;
                };

                let mm_clone = mm.clone();
                let ch_clone = channel_id.clone();
                let fname_clone = filename.clone();
                let upload_res = cx
                    .background_executor()
                    .spawn(async move { mm_clone.files().upload(&ch_clone, &fname_clone, &bytes) })
                    .await;

                let _ = this.update(cx, |this, cx| {
                    let current_key = if is_thread {
                        this.thread_composer_key.as_deref()
                    } else {
                        this.channel_composer_key.as_deref()
                    };
                    let attachments = if current_key == Some(target_key.as_str()) {
                        let Some(views) = this.main_views.as_mut() else {
                            return;
                        };
                        if is_thread {
                            &mut views.thread_composer.attachments
                        } else {
                            &mut views.channel_composer.attachments
                        }
                    } else if let Some(draft) = this.composer_drafts.get_mut(&target_key) {
                        &mut draft.attachments
                    } else {
                        return;
                    };

                    if let Some(att) = attachments.iter_mut().find(|a| a.local_id == local_id) {
                        att.status = match upload_res {
                            Ok(info) => composer::AttachmentStatus::Uploaded(info),
                            Err(err) => composer::AttachmentStatus::Failed(err.to_string()),
                        };
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn send_composer_message(
        &mut self,
        target: composer::ComposerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let is_thread = target.is_thread();
        let target_key = target.draft_key();
        let (message, file_ids, priority_meta) = {
            let comp = self.composer_for(&target);
            if !comp.can_send(cx) {
                return;
            }
            (
                comp.input.read(cx).value().to_string(),
                comp.uploaded_file_ids(),
                comp.priority.to_post_metadata(),
            )
        };

        {
            let comp = self.composer_for_mut(&target);
            comp.is_sending = true;
            comp.error = None;
            comp.active_popover = None;
        }
        cx.notify();

        let request = mattermost::CreatePostRequest {
            channel_id: target.channel_id().to_string(),
            message,
            root_id: target.root_id().map(str::to_string),
            file_ids,
            metadata: priority_meta.map(|p| mattermost::CreatePostMetadata { priority: Some(p) }),
        };

        let entity = cx.entity().downgrade();
        let channel_id = target.channel_id().to_string();
        let server_id = self.server_runtime.active_server_id();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { mm.posts().create(&request).map_err(|e| e.to_string()) })
                    .await;

                let _ = cx.update(|window, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        let current_key = if is_thread {
                            this.thread_composer_key.as_deref()
                        } else {
                            this.channel_composer_key.as_deref()
                        };

                        match result {
                            Ok(post) => {
                                if current_key == Some(target_key.as_str())
                                    && let Some(views) = this.main_views.as_mut()
                                {
                                    if is_thread {
                                        views.thread_composer.clear_after_send(window, cx);
                                    } else {
                                        views.channel_composer.clear_after_send(window, cx);
                                    }
                                }
                                this.composer_drafts.remove(&target_key);
                                if let Some(sid) = server_id.as_ref() {
                                    this.server_runtime.remove_draft(sid, &target_key);
                                }

                                let mut post_list = mattermost::PostList::default();
                                post_list.order.push(post.id.clone());
                                post_list.posts.insert(post.id.clone(), post.clone());

                                let payload = mattermost::ChannelPostsPayload {
                                    post_list,
                                    users: HashMap::new(),
                                    stats: None,
                                };
                                let is_active_server =
                                    this.server_runtime.active_server_id() == server_id;
                                if let Some(sid) = server_id.as_ref()
                                    && let Some(server_cache) = this.workspace_caches.get_mut(sid)
                                {
                                    let cache = server_cache
                                        .chat_caches
                                        .entry(channel_id.clone())
                                        .or_default();
                                    let is_new_post = !cache.posts_by_id.contains_key(&post.id);
                                    chat::merge_posts_into_cache(cache, payload, false);
                                    if is_new_post
                                        && !post.root_id.is_empty()
                                        && let Some(root) = cache.posts_by_id.get_mut(&post.root_id)
                                    {
                                        root.reply_count += 1;
                                    }

                                    if let Some(thread) = server_cache.active_thread.as_mut()
                                        && thread.channel_id == channel_id
                                        && (post.root_id == thread.root_post_id
                                            || post.id == thread.root_post_id)
                                    {
                                        if !thread.posts_by_id.contains_key(&post.id) {
                                            thread.chronological_ids.push(post.id.clone());
                                        }
                                        thread.posts_by_id.insert(post.id.clone(), post.clone());
                                        thread.chronological_ids.sort_by(|a, b| {
                                            let pa = &thread.posts_by_id[a];
                                            let pb = &thread.posts_by_id[b];
                                            pa.create_at.cmp(&pb.create_at).then_with(|| a.cmp(b))
                                        });
                                        if is_active_server && is_thread {
                                            this.thread_scroller.scroll_to_bottom();
                                        }
                                    }
                                }

                                if is_active_server
                                    && this.selected_channel_id.as_deref()
                                        == Some(channel_id.as_str())
                                {
                                    this.rebuild_active_timeline(!is_thread, cx);
                                    if !is_thread {
                                        this.scroll_chat_to_bottom(cx);
                                    }
                                }

                                if let Some(sid) = server_id.clone() {
                                    this.hydrate_post_files_if_missing(sid, &post, cx);
                                }
                            }
                            Err(err) => {
                                if current_key == Some(target_key.as_str())
                                    && let Some(views) = this.main_views.as_mut()
                                {
                                    let comp = if is_thread {
                                        &mut views.thread_composer
                                    } else {
                                        &mut views.channel_composer
                                    };
                                    comp.is_sending = false;
                                    comp.error = Some(err);
                                }
                            }
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    pub(crate) fn toggle_post_expanded(&mut self, post_id: String, cx: &mut Context<Self>) {
        if let Some(server_cache) = self.ensure_active_cache_mut()
            && !server_cache.expanded_post_ids.remove(&post_id)
        {
            server_cache.expanded_post_ids.insert(post_id);
        }
        cx.notify();
    }

    pub(crate) fn toggle_account_menu(&mut self, cx: &mut Context<Self>) {
        self.account_menu.toggle();
        cx.notify();
    }

    pub(crate) fn close_account_menu(&mut self, cx: &mut Context<Self>) {
        if self.account_menu.is_open {
            self.account_menu.close();
            cx.notify();
        }
    }

    pub(crate) fn current_zoned_now(&self) -> jiff::ZonedDateTime {
        let tz = self.display_settings().timezone;
        jiff::Timestamp::now().to_zoned_datetime(tz)
    }

    pub(crate) fn active_custom_status(&self) -> Option<mattermost::CustomStatus> {
        let session = self.session.as_ref()?;
        mattermost::parse_custom_status_from_user(&session.user, jiff::Timestamp::now())
    }

    pub(crate) fn open_custom_status_modal(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if !self.server_client_config.is_custom_status_enabled() {
            return;
        }
        self.account_menu.close();
        let now = self.current_zoned_now();
        let active = self.active_custom_status();
        let modal = custom_status::CustomStatusModalState::open(active.as_ref(), &now);
        let text_val = modal.text.clone();
        let date_val = modal.custom_date.clone();
        let time_val = modal.custom_time.clone();
        self.custom_status_modal = Some(modal);

        if let Some(window) = window {
            self.views()
                .custom_status_text_input
                .update(cx, |input, cx| {
                    input.set_value(text_val, window, cx);
                    input.focus(window, cx);
                });
            self.views()
                .custom_status_emoji_query_input
                .update(cx, |input, cx| {
                    input.set_value(String::new(), window, cx);
                });
            self.views()
                .custom_status_date_input
                .update(cx, |input, cx| {
                    input.set_value(date_val, window, cx);
                });
            self.views()
                .custom_status_time_input
                .update(cx, |input, cx| {
                    input.set_value(time_val, window, cx);
                });
        }
        cx.notify();
    }

    pub(crate) fn close_custom_status_modal(&mut self, cx: &mut Context<Self>) {
        if self
            .custom_status_modal
            .as_ref()
            .is_some_and(|m| !m.is_saving)
        {
            self.custom_status_modal = None;
            cx.notify();
        }
    }

    pub(crate) fn clear_custom_status_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.custom_status_modal.as_mut() {
            modal.clear_input();
            self.views()
                .custom_status_text_input
                .update(cx, |input, cx| {
                    input.set_value(String::new(), window, cx);
                });
            cx.notify();
        }
    }

    pub(crate) fn select_custom_status_preset(
        &mut self,
        preset: &custom_status::CustomStatusPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.custom_status_modal.as_mut() {
            modal.select_preset(preset);
            let next_text = modal.text.clone();
            self.views()
                .custom_status_text_input
                .update(cx, |input, cx| {
                    input.set_value(next_text, window, cx);
                });
            cx.notify();
        }
    }

    pub(crate) fn select_recent_custom_status(
        &mut self,
        status: &mattermost::CustomStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.custom_status_modal.as_mut() {
            modal.select_recent(status);
            let next_text = modal.text.clone();
            self.views()
                .custom_status_text_input
                .update(cx, |input, cx| {
                    input.set_value(next_text, window, cx);
                });
            cx.notify();
        }
    }

    pub(crate) fn save_custom_status(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let now = self.current_zoned_now();
        let payload = {
            let Some(modal) = self.custom_status_modal.as_mut() else {
                return;
            };
            if modal.is_saving {
                return;
            }
            match modal.build_payload(&now) {
                Ok(payload) => {
                    modal.is_saving = true;
                    modal.error = None;
                    payload
                }
                Err(err) => {
                    modal.error = Some(err);
                    cx.notify();
                    return;
                }
            }
        };
        cx.notify();

        cx.spawn(async move |this, cx| {
            let payload_for_req = payload.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.me()
                        .update_custom_status(&payload_for_req)
                        .map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(sess) = this.session.as_mut()
                            && let Ok(encoded) = serde_json::to_string(&payload)
                        {
                            sess.user.props.insert("customStatus".to_string(), encoded);
                        }
                        this.custom_status_modal = None;
                    }
                    Err(err) => {
                        if let Some(modal) = this.custom_status_modal.as_mut() {
                            modal.is_saving = false;
                            modal.error = Some(err.clone());
                        }
                        this.show_toast(format!("Failed to set custom status: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn clear_custom_status(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        self.account_menu.close();
        if let Some(modal) = self.custom_status_modal.as_mut() {
            if modal.is_saving {
                return;
            }
            modal.is_saving = true;
            modal.error = None;
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.me().unset_custom_status().map_err(|e| e.to_string()) })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(sess) = this.session.as_mut() {
                            sess.user.props.remove("customStatus");
                        }
                        this.custom_status_modal = None;
                    }
                    Err(err) => {
                        if let Some(modal) = this.custom_status_modal.as_mut() {
                            modal.is_saving = false;
                            modal.error = Some(err.clone());
                        }
                        this.show_toast(format!("Failed to clear custom status: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remove_recent_custom_status(
        &mut self,
        target: mattermost::CustomStatus,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let target_for_req = target.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.me()
                        .remove_recent_custom_status(&target_for_req)
                        .map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        let mut recents =
                            mattermost::parse_recent_custom_statuses(&this.preferences);
                        recents.retain(|r| r != &target);
                        if let Ok(encoded) = serde_json::to_string(&recents) {
                            if let Some(pref) = this.preferences.iter_mut().find(|p| {
                                p.category == mattermost::CUSTOM_STATUS_PREF_CATEGORY
                                    && p.name == mattermost::RECENT_CUSTOM_STATUSES_PREF_NAME
                            }) {
                                pref.value = encoded;
                            }
                        }
                    }
                    Err(err) => {
                        this.show_toast(format!("Failed to remove recent status: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_own_presence_status(
        &mut self,
        status: account::PresenceStatus,
        cx: &mut Context<Self>,
    ) {
        self.set_own_presence_status_with_dnd(status, None, cx);
    }

    pub(crate) fn set_dnd_with_duration(
        &mut self,
        duration: account::DndDuration,
        cx: &mut Context<Self>,
    ) {
        let now_secs = jiff::Timestamp::now().as_second();
        let tz = self.display_settings().timezone;
        let end_time = account::compute_dnd_end_time(duration, now_secs, &tz);
        self.set_own_presence_status_with_dnd(
            account::PresenceStatus::DoNotDisturb,
            Some(end_time),
            cx,
        );
    }

    pub(crate) fn open_dnd_custom_time_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_secs = jiff::Timestamp::now().as_second();
        let tz = self.display_settings().timezone;
        let (date_str, time_str) = account::default_custom_dnd_date_time(now_secs, &tz);
        self.views().dnd_custom_date_input.update(cx, |state, cx| {
            state.set_value(date_str, window, cx);
        });
        self.views().dnd_custom_time_input.update(cx, |state, cx| {
            state.set_value(time_str, window, cx);
        });
        self.account_menu.open_dnd_custom_modal();
        cx.notify();
    }

    pub(crate) fn submit_dnd_custom_time(&mut self, cx: &mut Context<Self>) {
        let date_str = self
            .views()
            .dnd_custom_date_input
            .read(cx)
            .value()
            .to_string();
        let time_str = self
            .views()
            .dnd_custom_time_input
            .read(cx)
            .value()
            .to_string();
        let now_secs = jiff::Timestamp::now().as_second();
        let tz = self.display_settings().timezone;
        match account::parse_and_validate_custom_dnd_datetime(&date_str, &time_str, now_secs, &tz) {
            Ok(end_time) => {
                self.set_own_presence_status_with_dnd(
                    account::PresenceStatus::DoNotDisturb,
                    Some(end_time),
                    cx,
                );
            }
            Err(err) => {
                if let Some(modal) = self.account_menu.dnd_custom_modal.as_mut() {
                    modal.error = Some(err);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn confirm_ooo_reset_modal(&mut self, cx: &mut Context<Self>) {
        let Some((target, dnd_end_time, dont_ask_again)) = self.account_menu.confirm_ooo_reset()
        else {
            return;
        };
        self.execute_status_update(target, dnd_end_time, true, dont_ask_again, cx);
    }

    fn set_own_presence_status_with_dnd(
        &mut self,
        status: account::PresenceStatus,
        dnd_end_time: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let current_status =
            account::PresenceStatus::from_str_or_offline(self.own_status.as_deref());
        let has_auto_reset =
            mattermost::has_auto_reset_manual_status(&self.preferences, &session.user.id);
        match self.account_menu.request_status_change(
            current_status,
            status,
            dnd_end_time,
            has_auto_reset,
        ) {
            account::StatusChangeAction::Ignored => {}
            account::StatusChangeAction::PromptOooReset => {
                cx.notify();
            }
            account::StatusChangeAction::Apply {
                status,
                dnd_end_time,
                disable_auto_responder,
            } => {
                self.execute_status_update(status, dnd_end_time, disable_auto_responder, false, cx);
            }
        }
    }

    fn execute_status_update(
        &mut self,
        status: account::PresenceStatus,
        dnd_end_time: Option<i64>,
        disable_auto_responder: bool,
        save_auto_reset_pref: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let user_id = mm.user_id().to_string();
        let statuses = self
            .sidebar_data
            .as_mut()
            .map(|s| &mut s.statuses_by_user_id);
        if !self
            .account_menu
            .begin_status_update(&user_id, status, &mut self.own_status, statuses)
        {
            return;
        }
        self.sync_active_runtime_state();
        let prev_dnd_end_time = self.own_dnd_end_time;
        self.own_dnd_end_time = if status == account::PresenceStatus::DoNotDisturb {
            dnd_end_time
        } else {
            None
        };
        cx.notify();

        let status_str = status.as_str().to_string();
        cx.spawn(async move |this, cx| {
            let result: Result<
                (
                    mattermost::UserStatus,
                    Option<mattermost::Preference>,
                    Option<mattermost::MattermostUser>,
                ),
                String,
            > = cx
                .background_executor()
                .spawn(async move {
                    let saved_pref = if save_auto_reset_pref {
                        let pref = mattermost::Preference::auto_reset_manual_status(&user_id);
                        mm.me()
                            .save_preferences(std::slice::from_ref(&pref))
                            .map_err(|e| e.to_string())?;
                        Some(pref)
                    } else {
                        None
                    };
                    let updated_user = if disable_auto_responder {
                        Some(
                            mm.me()
                                .patch_notify_props(&[(
                                    "auto_responder_active".to_string(),
                                    "false".to_string(),
                                )])
                                .map_err(|e| e.to_string())?,
                        )
                    } else {
                        None
                    };
                    let updated_status = mm
                        .me()
                        .update_presence(&status_str, dnd_end_time)
                        .map_err(|e| e.to_string())?;
                    Ok((updated_status, saved_pref, updated_user))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let uid = this
                    .session
                    .as_ref()
                    .map(|s| s.user.id.clone())
                    .unwrap_or_default();
                match result {
                    Ok((updated, saved_pref, updated_user)) => {
                        if let Some(pref) = saved_pref {
                            if let Some(existing) = this
                                .preferences
                                .iter_mut()
                                .find(|p| p.category == pref.category && p.name == pref.name)
                            {
                                existing.value = pref.value;
                            } else {
                                this.preferences.push(pref);
                            }
                            this.sync_preferences_to_workspace(cx);
                        }
                        if let Some(user) = updated_user {
                            this.apply_updated_user(user);
                        }
                        this.own_dnd_end_time = if updated.status == "dnd" {
                            Some(updated.dnd_end_time)
                        } else {
                            None
                        };
                        let statuses = this
                            .sidebar_data
                            .as_mut()
                            .map(|s| &mut s.statuses_by_user_id);
                        this.account_menu.finish_status_update_ok(
                            &uid,
                            &updated.status,
                            &mut this.own_status,
                            statuses,
                        );
                        this.sync_active_runtime_state();
                    }
                    Err(err) => {
                        this.own_dnd_end_time = prev_dnd_end_time;
                        let statuses = this
                            .sidebar_data
                            .as_mut()
                            .map(|s| &mut s.statuses_by_user_id);
                        this.account_menu.finish_status_update_err(
                            &uid,
                            err.clone(),
                            &mut this.own_status,
                            statuses,
                        );
                        this.sync_active_runtime_state();
                        this.show_toast(format!("Failed to update status: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_workspace_for_server_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_url_preview(cx);
        self.account_menu = account::AccountMenuState::default();
        self.custom_status_modal = None;
        self.own_status = None;
        self.own_dnd_end_time = None;
        self.error_message = None;
        self.login_notice = None;
        self.teams.clear();
        self.active_team_id = None;
        self.preferences.clear();
        self.server_client_config = ServerClientConfig::default();
        self.client_license = ClientLicense::default();
        self.sidebar_data = None;
        self.sidebar_loading = false;
        self.sidebar_error = None;
        self.selected_channel_id = None;
        self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
        self.pending_jump = None;
        self.search.mode = search::RhsMode::Closed;
        self.search.dropdown_open = false;
        self.channel_composer_key = None;
        self.thread_composer_key = None;
        self.composer_drafts.clear();
        self.custom_emojis.clear();
        self.hovered_post_key = None;
        self.post_overlay = None;
        self.post_emoji_query.clear();
        self.post_emoji_category = None;
        self.forward_modal = None;
        self.profile_modal = None;
        self.user_settings_modal = None;
        self.forward_channel_filter.clear();
        self.timezone_search_query.clear();
        self.views()
            .timezone_search_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.views()
            .auto_responder_message_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.toast_message = None;
        self.views_mut()
            .channel_composer
            .clear_after_send(window, cx);
        self.views_mut()
            .thread_composer
            .clear_after_send(window, cx);
        self.filter_query.clear();
        self.unread_only = false;
        self.views()
            .filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.views()
            .password_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_profile_password_inputs(window, cx);
    }

    pub(crate) fn reorder_server_by_id(
        &mut self,
        dragged_id: &servers::ServerId,
        target_id: &servers::ServerId,
        cx: &mut Context<Self>,
    ) {
        match self.server_runtime.move_server(dragged_id, target_id) {
            Ok(effects) => {
                if self.server_switcher.is_open {
                    self.server_switcher.selected_index = self.server_runtime.active_server_index();
                }
                self.apply_runtime_effects(effects, None, cx);
                cx.notify();
            }
            Err(err) => {
                eprintln!("Warning: failed to reorder servers in config.json: {err}");
            }
        }
    }

    pub(crate) fn switch_to_server_by_number(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.server_id_at_shortcut_number(number) else {
            return;
        };
        self.server_switcher.close();
        self.switch_to_server(server_id, window, cx);
    }

    fn team_display_name_for_tab(&self, team_id: Option<&str>) -> Option<String> {
        let tid = team_id?;
        self.teams.iter().find(|t| t.id == tid).map(|t| {
            if !t.display_name.trim().is_empty() {
                t.display_name.clone()
            } else {
                t.name.clone()
            }
        })
    }

    fn channel_display_name_for_tab(&self, ch_id: &str) -> Option<String> {
        let ch = self
            .sidebar_data
            .as_ref()
            .and_then(|s| s.channels.iter().find(|c| c.id == ch_id))
            .or_else(|| {
                self.active_cache()
                    .and_then(|c| c.channels_by_id.get(ch_id))
            })?;
        if ch.channel_type == "D"
            && let Some(session) = self.session.as_ref()
            && let Some(sidebar) = self.sidebar_data.as_ref()
            && let Some(other_id) =
                mattermost::get_user_id_from_channel_name(&session.user.id, &ch.name)
            && let Some(user) = sidebar.users_by_id.get(&other_id)
        {
            let name_format = self.display_settings().teammate_name_display;
            let formatted = user.formatted_name(name_format.as_str());
            if !formatted.is_empty() {
                return Some(if other_id == session.user.id {
                    format!("{formatted} (you)")
                } else {
                    formatted
                });
            }
        }
        if !ch.display_name.trim().is_empty() {
            Some(ch.display_name.clone())
        } else if !ch.name.trim().is_empty() {
            Some(ch.name.clone())
        } else {
            None
        }
    }

    fn current_tab_context(&self) -> servers::TabContext {
        let team_name = self.team_display_name_for_tab(self.active_team_id.as_deref());
        let channel_name = self
            .selected_channel_id
            .as_deref()
            .and_then(|ch_id| self.channel_display_name_for_tab(ch_id));
        let rhs_query = (!self.search.query.is_empty()).then(|| self.search.query.clone());
        servers::TabContext {
            team_id: self.active_team_id.clone(),
            team_name,
            channel_id: self.selected_channel_id.clone(),
            channel_name,
            active_thread_root_id: self.active_thread_root_id(),
            rhs_mode: self.search.mode,
            rhs_query,
            scroll_offset: None,
        }
    }

    fn current_tab_context_with_scroll(&self, cx: &App) -> servers::TabContext {
        let mut ctx = self.current_tab_context();
        if self.selected_channel_id.is_some() {
            let top = self.message_scroller.read(cx).logical_scroll_top();
            ctx.scroll_offset = Some(servers::TabScrollOffset::from_px(
                top.item_ix,
                f32::from(top.offset_in_item),
            ));
        }
        ctx
    }

    fn sync_active_tab_from_state(&mut self) {
        if let Some(server_id) = self.server_runtime.active_server_id() {
            let ctx = self.current_tab_context();
            self.server_runtime.sync_active_tab_context(&server_id, ctx);
        }
    }

    fn sync_tab_unreads_from_sidebar(&mut self) {
        let (Some(server_id), Some(sidebar)) = (
            self.server_runtime.active_server_id(),
            self.sidebar_data.as_ref(),
        ) else {
            return;
        };
        let crt_enabled = self.display_settings().collapsed_reply_threads;
        for ch in &sidebar.channels {
            let member = sidebar.members_by_channel.get(&ch.id);
            let category_muted = sidebar
                .categories
                .categories
                .iter()
                .any(|cat| cat.muted && cat.channel_ids.contains(&ch.id));
            let (is_unread, mentions, _, _) =
                mattermost::calculate_unread(ch, member, crt_enabled, category_muted);
            self.server_runtime
                .update_channel_unreads_for_tabs(&server_id, &ch.id, is_unread, mentions);
        }
    }

    pub(crate) fn open_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self.server_runtime.open_new_tab(&server_id, Some(leaving)) {
            Ok((_view_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn open_channel_in_new_tab(
        &mut self,
        channel_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        let target = servers::TabContext {
            team_id: self.active_team_id.clone(),
            team_name: self.team_display_name_for_tab(self.active_team_id.as_deref()),
            channel_name: self.channel_display_name_for_tab(&channel_id),
            channel_id: Some(channel_id),
            active_thread_root_id: None,
            rhs_mode: search::RhsMode::Closed,
            rhs_query: None,
            scroll_offset: None,
        };
        match self
            .server_runtime
            .open_channel_in_new_tab(&server_id, target, Some(leaving))
        {
            Ok((_view_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn reorder_tab_by_id(
        &mut self,
        dragged_id: &servers::ViewId,
        target_id: &servers::ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self
            .server_runtime
            .move_tab(&server_id, dragged_id, target_id, Some(leaving))
        {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn copy_tab_link(&mut self, view_id: servers::ViewId, cx: &mut Context<Self>) {
        let (Some(server_id), Some(session)) = (
            self.server_runtime.active_server_id(),
            self.session.as_ref(),
        ) else {
            return;
        };
        let Some(tab) = self
            .server_runtime
            .tab_bar_snapshot(&server_id)
            .and_then(|snap| snap.tabs.into_iter().find(|t| t.id == view_id))
        else {
            return;
        };
        let team_slug = tab
            .team_id
            .as_deref()
            .and_then(|tid| self.teams.iter().find(|t| t.id == tid))
            .map(|t| t.name.as_str());
        let channel = tab.channel_id.as_deref().and_then(|ch_id| {
            self.sidebar_data
                .as_ref()
                .and_then(|s| s.channels.iter().find(|c| c.id == ch_id))
                .or_else(|| {
                    self.active_cache()
                        .and_then(|c| c.channels_by_id.get(ch_id))
                })
        });
        let dm_username = channel.and_then(|ch| {
            if ch.channel_type != "D" {
                return None;
            }
            let other_id = mattermost::get_user_id_from_channel_name(&session.user.id, &ch.name)?;
            self.sidebar_data
                .as_ref()
                .and_then(|s| s.users_by_id.get(&other_id))
                .or_else(|| {
                    self.active_cache()
                        .and_then(|c| c.users_by_id.get(&other_id))
                })
                .map(|u| u.username.as_str())
        });
        let link = servers::format_tab_link(
            &session.server_url,
            team_slug,
            channel.map(|c| c.name.as_str()),
            channel.map(|c| c.channel_type.as_str()),
            dm_username,
            tab.active_thread_root_id.as_deref(),
        );
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.show_toast("Link copied to clipboard", false, cx);
    }

    pub(crate) fn switch_to_tab(
        &mut self,
        view_id: servers::ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self
            .server_runtime
            .switch_tab(&server_id, &view_id, Some(leaving))
        {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn close_tab(
        &mut self,
        view_id: servers::ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self
            .server_runtime
            .close_tab(&server_id, &view_id, Some(leaving))
        {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self
            .server_runtime
            .close_active_tab(&server_id, Some(leaving))
        {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn cycle_tab(&mut self, offset: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self
            .server_runtime
            .cycle_tab(&server_id, offset, Some(leaving))
        {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn switch_to_tab_by_number(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self
            .server_runtime
            .switch_tab_by_number(&server_id, number, Some(leaving))
        {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    fn apply_activated_tab(
        &mut self,
        tab: servers::TabSnapshot,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.clear_url_preview(cx);
        if self.session.is_none() {
            return;
        }
        if let Some(server_id) = self.server_runtime.active_server_id() {
            self.composer_drafts = self.server_runtime.server_drafts(&server_id);
        }
        let prev_rhs_mode = self.search.mode;
        let prev_rhs_query = self.search.query.clone();
        let next_rhs_query = tab.rhs_query.clone().unwrap_or_default();
        self.pending_tab_scroll_offset = tab.channel_id.clone().zip(tab.scroll_offset);

        let team_changed = tab.team_id.is_some() && tab.team_id != self.active_team_id;
        if team_changed && let Some(tid) = tab.team_id.clone() {
            self.active_team_id = Some(tid);
            self.pending_jump = tab.channel_id.clone().map(|channel_id| PendingJump {
                channel_id,
                thread_root_id: tab.active_thread_root_id.clone(),
                post_id: None,
            });
            self.search.mode = search::RhsMode::Closed;
            if let Some(cache) = self.ensure_active_cache_mut() {
                cache.active_thread = None;
                cache.active_timeline = Arc::new(Vec::new());
            }
            self.selected_channel_id = None;
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            self.refresh_sidebar(cx);
        } else {
            let mut restored_same_channel = false;
            if let Some(ch_id) = tab.channel_id.clone() {
                if self.selected_channel_id.as_deref() != Some(ch_id.as_str()) {
                    self.select_channel(ch_id, cx);
                } else {
                    restored_same_channel = true;
                }
            }
            if restored_same_channel
                && let Some((_, offset)) = self.pending_tab_scroll_offset.take()
            {
                let timeline_len = self
                    .active_cache()
                    .map(|c| c.active_timeline.len())
                    .unwrap_or(0);
                if timeline_len > 0 {
                    let clamped_ix = offset.item_ix.min(timeline_len.saturating_sub(1));
                    self.message_scroller.update(cx, |s, cx| {
                        s.scroll_to_offset(
                            ListOffset {
                                item_ix: clamped_ix,
                                offset_in_item: px(offset.offset_in_item_px()),
                            },
                            cx,
                        );
                    });
                }
            }
            match (tab.rhs_mode, tab.active_thread_root_id) {
                (search::RhsMode::Thread, Some(root_id)) => {
                    let already_open =
                        self.active_thread_root_id().as_deref() == Some(root_id.as_str());
                    if !already_open {
                        self.open_thread(root_id, window.as_deref_mut(), cx);
                    }
                }
                (search::RhsMode::Closed, _) => {
                    if let Some(cache) = self.ensure_active_cache_mut() {
                        cache.active_thread = None;
                    }
                    self.search.mode = search::RhsMode::Closed;
                }
                (mode, _) => {
                    if let Some(cache) = self.ensure_active_cache_mut() {
                        cache.active_thread = None;
                    }
                    self.search.mode = mode;
                    self.search.query = next_rhs_query.clone();
                    if let Some(w) = window.as_deref_mut() {
                        self.views().search_input.update(cx, |state, cx| {
                            state.set_value(next_rhs_query.clone(), w, cx);
                        });
                    }
                    let rhs_changed = prev_rhs_mode != mode || prev_rhs_query != next_rhs_query;
                    if rhs_changed || self.search.results.is_empty() {
                        match mode {
                            search::RhsMode::RecentMentions => self.fetch_recent_mentions(0, cx),
                            search::RhsMode::SavedMessages => self.fetch_saved_messages(cx),
                            search::RhsMode::SearchResults => {
                                if !next_rhs_query.trim().is_empty() {
                                    self.submit_search(0, None, cx);
                                } else {
                                    self.search.results.clear();
                                    self.search.has_searched = false;
                                }
                            }
                            search::RhsMode::Closed | search::RhsMode::Thread => {}
                        }
                    }
                }
            }
        }
        if let Some(w) = window.as_deref_mut() {
            self.sync_composer_drafts(w, cx);
        }
        self.sync_tab_unreads_from_sidebar();
    }

    pub(crate) fn clear_url_preview(&mut self, cx: &mut Context<Self>) {
        if self.url_preview.clear() {
            cx.notify();
        }
    }

    pub(crate) fn on_message_link_hover(
        &mut self,
        raw_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_url) = self.active_session.as_ref().map(|s| s.server_url()) else {
            self.clear_url_preview(cx);
            return;
        };
        let was_visible = self.url_preview.visible_url().is_some();
        let next_gen = self.url_preview.on_hover(raw_url, server_url);
        let is_visible = self.url_preview.visible_url().is_some();
        if was_visible != is_visible || next_gen.is_some() {
            cx.notify();
        }
        if let Some(generation) = next_gen {
            let entity = cx.entity().downgrade();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(links::URL_PREVIEW_TIMEOUT)
                        .await;
                    let _ = cx.update(|_window, cx| {
                        let _ = entity.update(cx, |this, cx| {
                            if this.url_preview.on_timeout(generation) {
                                cx.notify();
                            }
                        });
                    });
                })
                .detach();
        }
    }

    fn schedule_url_preview_unhover_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.url_preview.is_active() {
            return;
        }
        let epoch = self.url_hover_bridge.bump_check_epoch();
        let bridge = self.url_hover_bridge.clone();
        let entity = cx.entity().downgrade();
        cx.notify();
        window.on_next_frame(move |window, _cx| {
            window.on_next_frame(move |_window, cx| {
                if bridge.current_check_epoch() != epoch {
                    return;
                }
                if !bridge.was_painted_for(epoch) {
                    let _ = entity.update(cx, |this, cx| {
                        this.clear_url_preview(cx);
                    });
                }
            });
        });
    }

    pub(crate) fn handle_message_link_click(
        &mut self,
        raw_url: &str,
        open_mode: links::LinkOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_url) = self.active_session.as_ref().map(|s| s.server_url()) else {
            return;
        };
        match links::classify_link(raw_url, server_url) {
            links::LinkClassification::InternalRoute { route, .. } => {
                self.navigate_to_same_server_route(route, open_mode, window, cx);
            }
            links::LinkClassification::InternalOther { url }
            | links::LinkClassification::External { url } => {
                cx.open_url(&url);
            }
            links::LinkClassification::Ignored => {}
        }
    }

    fn open_new_tab_checked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return false;
        };
        self.flush_composer_drafts_to_runtime(window, cx);
        let leaving = self.current_tab_context_with_scroll(cx);
        match self.server_runtime.open_new_tab(&server_id, Some(leaving)) {
            Ok((_view_id, effects)) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                true
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
                false
            }
        }
    }

    fn navigate_to_resolved_link(
        &mut self,
        team_id: Option<String>,
        channel_id: Option<String>,
        root_post_id: Option<String>,
        open_mode: links::LinkOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open_mode == links::LinkOpenMode::NewTab && !self.open_new_tab_checked(window, cx) {
            return;
        }
        let team_changed =
            team_id.is_some() && team_id.as_deref() != self.active_team_id.as_deref();
        if team_changed && let Some(tid) = team_id {
            self.active_team_id = Some(tid);
            self.pending_jump = channel_id.map(|ch_id| PendingJump {
                channel_id: ch_id,
                thread_root_id: root_post_id,
                post_id: self.pending_focus_post_id.clone(),
            });
            self.search.mode = search::RhsMode::Closed;
            if let Some(cache) = self.ensure_active_cache_mut() {
                cache.active_thread = None;
                cache.active_timeline = Arc::new(Vec::new());
            }
            self.selected_channel_id = None;
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            self.refresh_sidebar(cx);
        } else {
            let target_channel_id = channel_id
                .clone()
                .or_else(|| self.selected_channel_id.clone());
            if let Some(ch_id) = channel_id
                && self.selected_channel_id.as_deref() != Some(ch_id.as_str())
            {
                self.select_channel(ch_id, cx);
            }
            if let (Some(ch_id), Some(root_id)) = (target_channel_id, root_post_id) {
                self.open_thread_in_channel(ch_id, root_id, Some(window), cx);
            }
        }
        cx.notify();
    }

    fn navigate_to_same_server_route(
        &mut self,
        route: links::SameServerRoute,
        open_mode: links::LinkOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let resolve_team_id = |team_name: &str| {
            self.teams
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(team_name))
                .map(|t| t.id.clone())
        };

        if open_mode == links::LinkOpenMode::NewTab
            && self.server_runtime.total_view_count() >= self.server_runtime.view_limit()
        {
            let limit = self.server_runtime.view_limit();
            self.show_toast(servers::format_view_limit_message(limit), true, cx);
            return;
        }

        match route {
            links::SameServerRoute::Channel { team, name } => {
                let team_id = resolve_team_id(&team).or_else(|| self.active_team_id.clone());
                let cached = self
                    .sidebar_data
                    .as_ref()
                    .and_then(|d| {
                        d.channels.iter().find(|c| {
                            c.name.eq_ignore_ascii_case(&name)
                                && (team_id.is_none()
                                    || c.team_id.is_empty()
                                    || Some(c.team_id.as_str()) == team_id.as_deref())
                        })
                    })
                    .or_else(|| {
                        self.active_cache().and_then(|sc| {
                            sc.channels_by_id.values().find(|c| {
                                c.name.eq_ignore_ascii_case(&name)
                                    && (team_id.is_none()
                                        || c.team_id.is_empty()
                                        || Some(c.team_id.as_str()) == team_id.as_deref())
                            })
                        })
                    })
                    .map(|c| c.id.clone());
                if let Some(ch_id) = cached {
                    self.navigate_to_resolved_link(
                        team_id,
                        Some(ch_id),
                        None,
                        open_mode,
                        window,
                        cx,
                    );
                    return;
                }
                let Some(tid) = team_id else {
                    self.show_toast(format!("Could not find team '{team}'."), true, cx);
                    return;
                };
                let entity = cx.entity().downgrade();
                window
                    .spawn(cx, async move |cx| {
                        let fetch_team_id = tid.clone();
                        let fetch_name = name.clone();
                        let res = cx
                            .background_executor()
                            .spawn(async move {
                                mm.channels().by_name_for_team(&fetch_team_id, &fetch_name)
                            })
                            .await;
                        let _ = cx.update(|window, cx| {
                            let _ = entity.update(cx, |this, cx| {
                                if this.server_runtime.active_server_id().as_ref()
                                    != Some(&server_id)
                                {
                                    return;
                                }
                                match res {
                                    Ok(ch) => {
                                        let ch_id = ch.id.clone();
                                        this.workspace_caches
                                            .entry(server_id)
                                            .or_default()
                                            .channels_by_id
                                            .insert(ch_id.clone(), ch);
                                        this.navigate_to_resolved_link(
                                            Some(tid),
                                            Some(ch_id),
                                            None,
                                            open_mode,
                                            window,
                                            cx,
                                        );
                                    }
                                    Err(err) => {
                                        this.show_toast(err.to_string(), true, cx);
                                    }
                                }
                            });
                        });
                    })
                    .detach();
            }
            links::SameServerRoute::Messages { team, identifier } => {
                let team_id = resolve_team_id(&team).or_else(|| self.active_team_id.clone());
                let me_id = self.session.as_ref().map(|s| s.user.id.clone());
                if let Some(username) = identifier.strip_prefix('@') {
                    let cached_user_id = self
                        .active_cache()
                        .into_iter()
                        .flat_map(|sc| sc.users_by_id.values())
                        .chain(
                            self.sidebar_data
                                .iter()
                                .flat_map(|s| s.users_by_id.values()),
                        )
                        .find(|u| u.username.eq_ignore_ascii_case(username))
                        .map(|u| u.id.clone());
                    if let (Some(me), Some(other_id)) =
                        (me_id.as_deref(), cached_user_id.as_deref())
                    {
                        let cached_dm = self
                            .sidebar_data
                            .as_ref()
                            .and_then(|d| {
                                d.channels.iter().find(|c| {
                                    c.channel_type == "D"
                                        && mattermost::get_user_id_from_channel_name(me, &c.name)
                                            .as_deref()
                                            == Some(other_id)
                                })
                            })
                            .or_else(|| {
                                self.active_cache().and_then(|sc| {
                                    sc.channels_by_id.values().find(|c| {
                                        c.channel_type == "D"
                                            && mattermost::get_user_id_from_channel_name(
                                                me, &c.name,
                                            )
                                            .as_deref()
                                                == Some(other_id)
                                    })
                                })
                            })
                            .map(|c| c.id.clone());
                        if let Some(ch_id) = cached_dm {
                            self.navigate_to_resolved_link(
                                team_id,
                                Some(ch_id),
                                None,
                                open_mode,
                                window,
                                cx,
                            );
                            return;
                        }
                    }
                    let entity = cx.entity().downgrade();
                    let username = username.to_string();
                    window
                        .spawn(cx, async move |cx| {
                            let res = cx
                                .background_executor()
                                .spawn(async move {
                                    let other_id = match cached_user_id {
                                        Some(id) => id,
                                        None => {
                                            let users = mm
                                                .users()
                                                .by_usernames(std::slice::from_ref(&username))?;
                                            users.into_values().next().map(|u| u.id).ok_or_else(
                                                || {
                                                    mattermost::MattermostError::InvalidInput(
                                                        format!("User '@{username}' not found."),
                                                    )
                                                },
                                            )?
                                        }
                                    };
                                    mm.channels().direct(&other_id)
                                })
                                .await;
                            let _ = cx.update(|window, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if this.server_runtime.active_server_id().as_ref()
                                        != Some(&server_id)
                                    {
                                        return;
                                    }
                                    match res {
                                        Ok(ch) => {
                                            let ch_id = ch.id.clone();
                                            this.workspace_caches
                                                .entry(server_id)
                                                .or_default()
                                                .channels_by_id
                                                .insert(ch_id.clone(), ch);
                                            this.navigate_to_resolved_link(
                                                team_id,
                                                Some(ch_id),
                                                None,
                                                open_mode,
                                                window,
                                                cx,
                                            );
                                        }
                                        Err(err) => {
                                            this.show_toast(err.to_string(), true, cx);
                                        }
                                    }
                                });
                            });
                        })
                        .detach();
                } else {
                    let cached = self
                        .sidebar_data
                        .as_ref()
                        .and_then(|d| {
                            d.channels
                                .iter()
                                .find(|c| c.name.eq_ignore_ascii_case(&identifier))
                        })
                        .or_else(|| {
                            self.active_cache().and_then(|sc| {
                                sc.channels_by_id
                                    .values()
                                    .find(|c| c.name.eq_ignore_ascii_case(&identifier))
                            })
                        })
                        .map(|c| c.id.clone());
                    if let Some(ch_id) = cached {
                        self.navigate_to_resolved_link(
                            team_id,
                            Some(ch_id),
                            None,
                            open_mode,
                            window,
                            cx,
                        );
                        return;
                    }
                    let Some(tid) = team_id else {
                        self.show_toast(format!("Could not find team '{team}'."), true, cx);
                        return;
                    };
                    let entity = cx.entity().downgrade();
                    window
                        .spawn(cx, async move |cx| {
                            let fetch_team_id = tid.clone();
                            let fetch_name = identifier.clone();
                            let res = cx
                                .background_executor()
                                .spawn(async move {
                                    mm.channels().by_name_for_team(&fetch_team_id, &fetch_name)
                                })
                                .await;
                            let _ = cx.update(|window, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if this.server_runtime.active_server_id().as_ref()
                                        != Some(&server_id)
                                    {
                                        return;
                                    }
                                    match res {
                                        Ok(ch) => {
                                            let ch_id = ch.id.clone();
                                            this.workspace_caches
                                                .entry(server_id)
                                                .or_default()
                                                .channels_by_id
                                                .insert(ch_id.clone(), ch);
                                            this.navigate_to_resolved_link(
                                                Some(tid),
                                                Some(ch_id),
                                                None,
                                                open_mode,
                                                window,
                                                cx,
                                            );
                                        }
                                        Err(err) => {
                                            this.show_toast(err.to_string(), true, cx);
                                        }
                                    }
                                });
                            });
                        })
                        .detach();
                }
            }
            links::SameServerRoute::Permalink { team, post_id } => {
                let team_id = resolve_team_id(&team);
                if let Some(post) = self.find_post(&post_id) {
                    let ch_id = post.channel_id.clone();
                    let root_id = if post.root_id.is_empty() {
                        post.id.clone()
                    } else {
                        post.root_id.clone()
                    };
                    self.navigate_to_resolved_link(
                        team_id,
                        Some(ch_id),
                        Some(root_id),
                        open_mode,
                        window,
                        cx,
                    );
                    return;
                }
                let entity = cx.entity().downgrade();
                window
                    .spawn(cx, async move |cx| {
                        let res = cx
                            .background_executor()
                            .spawn(async move { mm.posts().get(&post_id) })
                            .await;
                        let _ = cx.update(|window, cx| {
                            let _ = entity.update(cx, |this, cx| match res {
                                Ok(post) => {
                                    let ch_id = post.channel_id.clone();
                                    let root_id = if post.root_id.is_empty() {
                                        post.id.clone()
                                    } else {
                                        post.root_id.clone()
                                    };
                                    this.navigate_to_resolved_link(
                                        team_id,
                                        Some(ch_id),
                                        Some(root_id),
                                        open_mode,
                                        window,
                                        cx,
                                    );
                                }
                                Err(err) => {
                                    this.show_toast(err.to_string(), true, cx);
                                }
                            });
                        });
                    })
                    .detach();
            }
        }
    }

    pub(crate) fn reload_active_view(&mut self, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return;
        }
        self.refresh_sidebar(cx);
        self.refresh_active_channel(cx);
    }

    pub(crate) fn hard_reload_active_view(&mut self, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return;
        }
        if let Some(server_cache) = self.ensure_active_cache_mut() {
            server_cache.clear_heavy();
        }
        if let Some(user_id) = self.session.as_ref().map(|s| s.user.id.clone()) {
            self.ensure_avatar_loaded(&user_id, cx);
        }
        self.refresh_sidebar(cx);
        self.refresh_active_channel(cx);
        self.show_toast("Cleared local cache and reloaded", false, cx);
    }

    pub(crate) fn switch_to_server(
        &mut self,
        server_id: servers::ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leaving = self.capture_active_session_context(window, cx);
        match self.server_runtime.switch_to(&server_id, leaving) {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                eprintln!("Warning: failed to switch server: {err}");
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.server_runtime.sign_out() {
            Ok(effects) => {
                self.apply_runtime_effects(effects, Some(window), cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(err.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn show_toast(
        &mut self,
        message: impl Into<SharedString>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast_message = Some((message.into(), is_error, seq));
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .toast_message
                    .as_ref()
                    .is_some_and(|(_, _, s)| *s == seq)
                {
                    this.toast_message = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn find_post(&self, post_id: &str) -> Option<&mattermost::Post> {
        let server_cache = self.active_cache()?;
        if let Some(thread) = &server_cache.active_thread
            && let Some(post) = thread.posts_by_id.get(post_id)
        {
            return Some(post);
        }
        for cache in server_cache.chat_caches.values() {
            if let Some(post) = cache.posts_by_id.get(post_id) {
                return Some(post);
            }
        }
        None
    }

    fn update_post_in_caches(
        &mut self,
        post_id: &str,
        mut f: impl FnMut(&mut mattermost::Post),
    ) -> bool {
        let mut updated_active = false;
        let active_channel = self.selected_channel_id.clone();

        if let Some(server_cache) = self.ensure_active_cache_mut() {
            for (ch_id, cache) in &mut server_cache.chat_caches {
                if let Some(post) = cache.posts_by_id.get_mut(post_id) {
                    f(post);
                    if active_channel.as_deref() == Some(ch_id.as_str()) {
                        updated_active = true;
                    }
                }
            }
            if let Some(thread) = &mut server_cache.active_thread
                && let Some(post) = thread.posts_by_id.get_mut(post_id)
            {
                f(post);
            }
        }
        updated_active
    }

    pub(crate) fn open_post_overlay(
        &mut self,
        post_id: String,
        row_key: String,
        channel_id: String,
        kind: chat::PostOverlayKind,
        anchor: Point<Pixels>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let same_overlay = self
            .post_overlay
            .as_ref()
            .is_some_and(|o| o.post_id == post_id && o.row_key == row_key && o.kind == kind);
        if same_overlay {
            self.post_overlay = None;
            cx.notify();
            return;
        }
        if matches!(kind, chat::PostOverlayKind::EmojiPicker) {
            self.post_emoji_query.clear();
            self.post_emoji_category = None;
            if let Some(window) = window {
                let input = self.views().post_emoji_query_input.clone();
                input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                    state.focus(window, cx);
                });
            }
        }
        self.post_overlay = Some(chat::PostOverlayState {
            post_id,
            row_key,
            channel_id,
            kind,
            anchor,
        });
        cx.notify();
    }

    pub(crate) fn close_post_overlay(&mut self, cx: &mut Context<Self>) {
        if self.post_overlay.is_some() {
            self.post_overlay = None;
            cx.notify();
        }
    }

    pub(crate) fn set_post_emoji_category(
        &mut self,
        category: Option<composer::EmojiCategory>,
        cx: &mut Context<Self>,
    ) {
        self.post_emoji_category = category;
        cx.notify();
    }

    fn is_thumbsup_alias(name: &str) -> bool {
        matches!(name, "+1" | "thumbsup")
    }

    fn reactions_match(a: &str, b: &str) -> bool {
        a == b || (Self::is_thumbsup_alias(a) && Self::is_thumbsup_alias(b))
    }

    pub(crate) fn toggle_post_reaction(
        &mut self,
        post_id: String,
        emoji_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let user_id = session.user.id.clone();

        let existing_emoji_name = self.find_post(&post_id).and_then(|post| {
            post.metadata.as_ref().and_then(|m| {
                m.reactions
                    .iter()
                    .find(|r| {
                        r.user_id == user_id && Self::reactions_match(&r.emoji_name, &emoji_name)
                    })
                    .map(|r| r.emoji_name.clone())
            })
        });

        let removing = existing_emoji_name.is_some();
        let api_emoji_name = existing_emoji_name.unwrap_or_else(|| emoji_name.clone());

        let updated_active = self.update_post_in_caches(&post_id, |post| {
            let meta = post.metadata.get_or_insert_with(Default::default);
            if removing {
                meta.reactions.retain(|r| {
                    !(r.user_id == user_id && Self::reactions_match(&r.emoji_name, &api_emoji_name))
                });
            } else {
                meta.reactions.push(mattermost::Reaction {
                    user_id: user_id.clone(),
                    post_id: post_id.clone(),
                    emoji_name: api_emoji_name.clone(),
                    create_at: 0,
                });
            }
        });
        if updated_active {
            self.rebuild_active_timeline(true, cx);
        } else {
            cx.notify();
        }

        let pid = post_id.clone();
        let ename = api_emoji_name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if removing {
                        mm.posts()
                            .remove_reaction(&pid, &ename)
                            .map(|_| None)
                            .map_err(|e| e.to_string())
                    } else {
                        mm.posts()
                            .add_reaction(&pid, &ename)
                            .map(Some)
                            .map_err(|e| e.to_string())
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Some(saved)) => {
                        let rebuilt = this.update_post_in_caches(&post_id, |post| {
                            let meta = post.metadata.get_or_insert_with(Default::default);
                            if let Some(existing) = meta.reactions.iter_mut().find(|r| {
                                r.user_id == saved.user_id
                                    && Self::reactions_match(&r.emoji_name, &saved.emoji_name)
                            }) {
                                *existing = saved.clone();
                            }
                        });
                        if rebuilt {
                            this.rebuild_active_timeline(true, cx);
                        }
                    }
                    Ok(None) => {}
                    Err(err) => {
                        // Revert optimistic reaction
                        let rebuilt = this.update_post_in_caches(&post_id, |post| {
                            let meta = post.metadata.get_or_insert_with(Default::default);
                            if removing {
                                meta.reactions.push(mattermost::Reaction {
                                    user_id: user_id.clone(),
                                    post_id: post_id.clone(),
                                    emoji_name: api_emoji_name.clone(),
                                    create_at: 0,
                                });
                            } else {
                                meta.reactions.retain(|r| {
                                    !(r.user_id == user_id
                                        && Self::reactions_match(&r.emoji_name, &api_emoji_name))
                                });
                            }
                        });
                        if rebuilt {
                            this.rebuild_active_timeline(true, cx);
                        }
                        this.show_toast(err, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn toggle_save_post(&mut self, post_id: String, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let was_saved = mattermost::is_post_saved(&self.preferences, &post_id);
        let removed_from_rhs = if was_saved {
            self.preferences
                .retain(|p| !(p.is_flagged_post() && p.name == post_id));
            search::apply_saved_post_to_rhs_list(
                self.search.mode,
                &mut self.search.results,
                None,
                &post_id,
                false,
                None,
            )
        } else {
            self.preferences
                .push(Preference::flagged_post(mm.user_id(), &post_id));
            let post_for_rhs = self
                .find_post(&post_id)
                .or_else(|| {
                    self.search
                        .results
                        .iter()
                        .find(|item| item.post.id == post_id)
                        .map(|item| &item.post)
                })
                .cloned();
            search::apply_saved_post_to_rhs_list(
                self.search.mode,
                &mut self.search.results,
                post_for_rhs,
                &post_id,
                true,
                None,
            )
        };
        cx.notify();

        let pid = post_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if was_saved {
                        mm.posts().unsave(&pid).map_err(|e| e.to_string())
                    } else {
                        mm.posts().save(&pid).map_err(|e| e.to_string())
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.show_toast(
                        if was_saved {
                            "Removed from saved messages"
                        } else {
                            "Message saved"
                        },
                        false,
                        cx,
                    );
                }
                Err(err) => {
                    if was_saved {
                        this.preferences.push(Preference::flagged_post(
                            this.session
                                .as_ref()
                                .map(|s| s.user.id.as_str())
                                .unwrap_or_default(),
                            &post_id,
                        ));
                        if let Some((idx, item)) = removed_from_rhs {
                            search::apply_saved_post_to_rhs_list(
                                this.search.mode,
                                &mut this.search.results,
                                Some(item.post),
                                &post_id,
                                true,
                                Some(idx),
                            );
                        }
                    } else {
                        this.preferences
                            .retain(|p| !(p.is_flagged_post() && p.name == post_id));
                        search::apply_saved_post_to_rhs_list(
                            this.search.mode,
                            &mut this.search.results,
                            None,
                            &post_id,
                            false,
                            None,
                        );
                    }
                    this.show_toast(err, true, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn toggle_pin_post(&mut self, post_id: String, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let Some(post) = self.find_post(&post_id) else {
            return;
        };
        let was_pinned = post.is_pinned;
        let channel_id = post.channel_id.clone();

        let updated_active = self.update_post_in_caches(&post_id, |p| {
            p.is_pinned = !was_pinned;
        });
        if let Some(server_cache) = self.workspace_caches.get_mut(&server_id)
            && let Some(cache) = server_cache.chat_caches.get_mut(&channel_id)
            && let Some(stats) = cache.stats.as_mut()
        {
            if was_pinned {
                stats.pinnedpost_count = (stats.pinnedpost_count - 1).max(0);
            } else {
                stats.pinnedpost_count += 1;
            }
        }
        if updated_active {
            self.rebuild_active_timeline(true, cx);
        } else {
            cx.notify();
        }

        let pid = post_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if was_pinned {
                        mm.posts().unpin(&pid).map_err(|e| e.to_string())
                    } else {
                        mm.posts().pin(&pid).map_err(|e| e.to_string())
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.show_toast(
                        if was_pinned {
                            "Unpinned from channel"
                        } else {
                            "Pinned to channel"
                        },
                        false,
                        cx,
                    );
                }
                Err(err) => {
                    let is_active =
                        this.server_runtime.active_server_id().as_ref() == Some(&server_id);
                    if let Some(server_cache) = this.workspace_caches.get_mut(&server_id) {
                        for cache in server_cache.chat_caches.values_mut() {
                            if let Some(p) = cache.posts_by_id.get_mut(&post_id) {
                                p.is_pinned = was_pinned;
                            }
                        }
                        if let Some(thread) = server_cache.active_thread.as_mut()
                            && let Some(p) = thread.posts_by_id.get_mut(&post_id)
                        {
                            p.is_pinned = was_pinned;
                        }
                        if let Some(cache) = server_cache.chat_caches.get_mut(&channel_id)
                            && let Some(stats) = cache.stats.as_mut()
                        {
                            if was_pinned {
                                stats.pinnedpost_count += 1;
                            } else {
                                stats.pinnedpost_count = (stats.pinnedpost_count - 1).max(0);
                            }
                        }
                    }
                    if is_active && this.selected_channel_id.as_deref() == Some(channel_id.as_str())
                    {
                        this.rebuild_active_timeline(true, cx);
                    }
                    this.show_toast(err, true, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn mark_post_as_unread(&mut self, post_id: String, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(server_id) = self.server_runtime.active_server_id() else {
            return;
        };
        let pid = post_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.posts().mark_unread(&pid).map_err(|e| e.to_string()) })
                .await;

            let _ = this.update(cx, |this, cx| match result {
                Ok(unread) => {
                    let is_active =
                        this.server_runtime.active_server_id().as_ref() == Some(&server_id);
                    if is_active
                        && let Some(sidebar) = this.sidebar_data.as_mut()
                        && let Some(member) = sidebar.members_by_channel.get_mut(&unread.channel_id)
                    {
                        member.last_viewed_at = unread.last_viewed_at;
                        member.msg_count = unread.msg_count;
                        member.mention_count = unread.mention_count;
                        member.msg_count_root = unread.msg_count_root;
                        member.mention_count_root = unread.mention_count_root;
                    }
                    if let Some(server_cache) = this.workspace_caches.get_mut(&server_id)
                        && let Some(cache) = server_cache.chat_caches.get_mut(&unread.channel_id)
                    {
                        cache.initial_last_viewed_at = unread.last_viewed_at;
                    }
                    if is_active
                        && this.selected_channel_id.as_deref() == Some(unread.channel_id.as_str())
                    {
                        this.rebuild_active_timeline(true, cx);
                    }
                    this.show_toast("Marked as unread", false, cx);
                }
                Err(err) => this.show_toast(err, true, cx),
            });
        })
        .detach();
    }

    pub(crate) fn set_post_reminder(
        &mut self,
        post_id: String,
        target_time_secs: i64,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let pid = post_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.posts()
                        .set_reminder(&pid, target_time_secs)
                        .map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.show_toast(format!("Reminder set: {label}"), false, cx),
                Err(err) => this.show_toast(err, true, cx),
            });
        })
        .detach();
    }

    fn current_team_name(&self) -> &str {
        self.active_team_id
            .as_deref()
            .and_then(|id| self.teams.iter().find(|t| t.id == id))
            .map(|t| t.name.as_str())
            .unwrap_or("")
    }

    pub(crate) fn copy_post_link(&mut self, post_id: String, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let link =
            mattermost::post_permalink(&session.server_url, self.current_team_name(), &post_id);
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.show_toast("Link copied to clipboard", false, cx);
    }

    pub(crate) fn copy_post_text(&mut self, post_id: String, cx: &mut Context<Self>) {
        let Some(post) = self.find_post(&post_id) else {
            return;
        };
        let text = post.message.clone();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_toast("Text copied to clipboard", false, cx);
    }

    pub(crate) fn reply_to_post(
        &mut self,
        post_id: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let root_id = self
            .find_post(&post_id)
            .map(|p| {
                if p.root_id.is_empty() {
                    p.id.clone()
                } else {
                    p.root_id.clone()
                }
            })
            .unwrap_or(post_id);
        self.post_overlay = None;
        self.open_thread(root_id, window, cx);
    }

    pub(crate) fn open_forward_modal(
        &mut self,
        post_id: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.post_overlay = None;
        self.forward_channel_filter.clear();
        if let Some(window) = window {
            self.views()
                .forward_channel_filter_input
                .update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.focus(window, cx);
                });
            self.views()
                .forward_comment_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.forward_modal = Some(chat::ForwardModalState {
            post_id,
            selected_channel_id: None,
            is_submitting: false,
            error: None,
        });
        cx.notify();
    }

    pub(crate) fn select_forward_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        if let Some(modal) = &mut self.forward_modal {
            modal.selected_channel_id = Some(channel_id);
            modal.error = None;
            cx.notify();
        }
    }

    pub(crate) fn close_forward_modal(&mut self, cx: &mut Context<Self>) {
        if self.forward_modal.is_some() {
            self.forward_modal = None;
            cx.notify();
        }
    }

    pub(crate) fn open_profile_modal(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let expected_user_id = session.user.id.clone();
        self.account_menu.close();
        self.post_overlay = None;
        self.forward_modal = None;
        self.search.dropdown_open = false;
        self.user_settings_modal = None;
        self.profile_modal = Some(profile::ProfileModalState::open(&session.user));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (user_res, config_res) = cx
                .background_executor()
                .spawn(async move {
                    let user = mm.me().fetch().map_err(|e| e.to_string());
                    let config = mm.client_config().map_err(|e| e.to_string());
                    (user, config)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let Some(current_user) = this
                    .session
                    .as_ref()
                    .filter(|s| s.user.id == expected_user_id)
                    .map(|s| s.user.clone())
                else {
                    return;
                };

                let is_busy = this.profile_modal.as_ref().is_some_and(|m| m.is_busy());
                let mut refresh_err: Option<String> = None;

                match config_res {
                    Ok(config) => {
                        if !is_busy {
                            this.server_client_config = config;
                        }
                    }
                    Err(err) => {
                        refresh_err = Some(err);
                    }
                }

                let mut latest_user = current_user;
                match user_res {
                    Ok(user) => {
                        if !is_busy {
                            latest_user = user.clone();
                            this.apply_updated_user(user);
                            this.rebuild_active_timeline(true, cx);
                        }
                    }
                    Err(err) if refresh_err.is_none() => {
                        refresh_err = Some(err);
                    }
                    Err(_) => {}
                }

                if let Some(modal) = this.profile_modal.as_mut() {
                    modal.finish_refresh(&latest_user, refresh_err);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn close_profile_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .profile_modal
            .as_ref()
            .is_some_and(|modal| modal.can_close())
        {
            self.clear_profile_password_inputs(window, cx);
            self.profile_modal = None;
            cx.notify();
        }
    }

    pub(crate) fn begin_profile_edit(
        &mut self,
        section: profile::ProfileSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(user) = self.session.as_ref().map(|s| s.user.clone()) else {
            return;
        };
        let locks = profile::ProfileLocks::from_user_and_config(&user, &self.server_client_config);
        let Some(modal) = self.profile_modal.as_mut() else {
            return;
        };
        modal.draft = profile::ProfileDraft::from_user(&user);
        if !modal.begin_edit(section, &locks) {
            return;
        }
        let draft = modal.draft.clone();
        match section {
            profile::ProfileSection::FullName => {
                self.views()
                    .profile_first_name_input
                    .update(cx, |state, cx| {
                        state.set_value(&draft.first_name, window, cx)
                    });
                self.views()
                    .profile_last_name_input
                    .update(cx, |state, cx| {
                        state.set_value(&draft.last_name, window, cx)
                    });
            }
            profile::ProfileSection::Username => {
                self.views()
                    .profile_username_input
                    .update(cx, |state, cx| state.set_value(&draft.username, window, cx));
            }
            profile::ProfileSection::Nickname => {
                self.views()
                    .profile_nickname_input
                    .update(cx, |state, cx| state.set_value(&draft.nickname, window, cx));
            }
            profile::ProfileSection::Position => {
                self.views()
                    .profile_position_input
                    .update(cx, |state, cx| state.set_value(&draft.position, window, cx));
            }
            profile::ProfileSection::Email => {
                self.views()
                    .profile_email_input
                    .update(cx, |state, cx| state.set_value(&draft.email, window, cx));
            }
        }
        cx.notify();
    }

    pub(crate) fn cancel_profile_edit(&mut self, cx: &mut Context<Self>) {
        let Some(user) = self.session.as_ref().map(|s| s.user.clone()) else {
            return;
        };
        if let Some(modal) = self.profile_modal.as_mut() {
            modal.cancel_edit(&user);
            cx.notify();
        }
    }

    pub(crate) fn save_profile_section(
        &mut self,
        section: profile::ProfileSection,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let locks =
            profile::ProfileLocks::from_user_and_config(&session.user, &self.server_client_config);
        let mut optimistic_user = session.user.clone();
        let pending = match self.profile_modal.as_mut() {
            Some(modal) => {
                match modal.prepare_section_save(section, &mut optimistic_user, &locks) {
                    Ok(pending) => pending,
                    Err(err) => {
                        modal.error = Some(err);
                        cx.notify();
                        return;
                    }
                }
            }
            None => return,
        };

        self.apply_updated_user(optimistic_user);
        self.rebuild_active_timeline(true, cx);
        cx.notify();

        let expected_user_id = mm.user_id().to_string();
        cx.spawn(async move |this, cx| {
            let patch = pending.request.clone();
            let result = cx
                .background_executor()
                .spawn(async move { mm.me().update_profile(&patch).map_err(|e| e.to_string()) })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this
                    .session
                    .as_ref()
                    .is_none_or(|s| s.user.id != expected_user_id)
                {
                    return;
                }
                match result {
                    Ok(updated_user) => {
                        this.apply_updated_user(updated_user.clone());
                        this.rebuild_active_timeline(true, cx);
                        if let Some(modal) = this.profile_modal.as_mut() {
                            modal.finish_save_ok(&updated_user);
                        }
                    }
                    Err(err) => {
                        let mut rolled_back = this
                            .session
                            .as_ref()
                            .map(|s| s.user.clone())
                            .unwrap_or_default();
                        if let Some(modal) = this.profile_modal.as_mut() {
                            modal.finish_save_err(err, &mut rolled_back, &pending);
                        }
                        this.apply_updated_user(rolled_back);
                        this.rebuild_active_timeline(true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_profile_picture_action(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<mattermost::ServerSession> {
        let mm = self.server_session()?;
        let session = self.session.as_ref()?;
        let locks =
            profile::ProfileLocks::from_user_and_config(&session.user, &self.server_client_config);
        if let Some(modal) = self.profile_modal.as_mut()
            && let Err(err) = modal.begin_picture_action(&locks)
        {
            modal.error = Some(err);
            cx.notify();
            return None;
        }
        cx.notify();
        Some(mm)
    }

    fn finish_profile_picture_action(
        &mut self,
        expected_user_id: &str,
        result: Result<Option<mattermost::MattermostUser>, String>,
        cx: &mut Context<Self>,
    ) {
        if self
            .session
            .as_ref()
            .is_none_or(|s| s.user.id != expected_user_id)
        {
            return;
        }
        match result {
            Ok(maybe_user) => {
                if let Some(user) = maybe_user {
                    self.apply_updated_user(user);
                }
                if let Some(cache) = self.ensure_active_cache_mut() {
                    cache.avatars.remove(expected_user_id);
                }
                self.ensure_avatar_loaded(expected_user_id, cx);
                if let Some(modal) = self.profile_modal.as_mut() {
                    modal.finish_picture_ok();
                }
            }
            Err(err) => {
                if let Some(modal) = self.profile_modal.as_mut() {
                    modal.finish_picture_err(err);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn upload_profile_picture(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.begin_profile_picture_action(cx) else {
            return;
        };

        let expected_user_id = mm.user_id().to_string();
        let max_file_size = self
            .server_client_config
            .max_file_size
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|v| *v > 0);
        let paths_rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a profile picture".into()),
        });

        cx.spawn(async move |this, cx| {
            let selected = match paths_rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(err)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.finish_profile_picture_action(
                            &expected_user_id,
                            Err(format!("File dialog failed: {err}")),
                            cx,
                        );
                    });
                    return;
                }
                Err(_) => None,
            };

            let Some(path) = selected else {
                let _ = this.update(cx, |this, cx| {
                    if let Some(modal) = this.profile_modal.as_mut() {
                        modal.finish_picture_ok();
                    }
                    cx.notify();
                });
                return;
            };

            let filename = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("profile.png")
                .to_string();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&path)
                        .map_err(|err| format!("Failed to read image: {err}"))?;
                    if let Some(limit) = max_file_size
                        && bytes.len() > limit
                    {
                        return Err(format!(
                            "Selected image exceeds maximum allowed size ({limit} bytes)."
                        ));
                    }
                    mm.me()
                        .upload_profile_image(&filename, &bytes)
                        .map_err(|e| e.to_string())?;
                    Ok(mm.me().fetch().ok())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.finish_profile_picture_action(&expected_user_id, result, cx);
            });
        })
        .detach();
    }

    pub(crate) fn delete_profile_picture(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.begin_profile_picture_action(cx) else {
            return;
        };

        let expected_user_id = mm.user_id().to_string();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.me().delete_profile_image().map_err(|e| e.to_string())?;
                    Ok(mm.me().fetch().ok())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.finish_profile_picture_action(&expected_user_id, result, cx);
            });
        })
        .detach();
    }

    fn clear_profile_password_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.views()
            .profile_current_password_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.views()
            .profile_new_password_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.views()
            .profile_confirm_password_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    pub(crate) fn select_profile_tab(
        &mut self,
        tab: profile::ProfileTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.profile_modal.as_mut() else {
            return;
        };
        if !modal.select_tab(tab) {
            return;
        }
        self.clear_profile_password_inputs(window, cx);
        if tab == profile::ProfileTab::Security {
            self.load_profile_security_data(cx);
        }
        cx.notify();
    }

    pub(crate) fn load_profile_security_data(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let expected_user_id = mm.user_id().to_string();
        if let Some(modal) = self.profile_modal.as_mut() {
            modal.begin_security_load();
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (sessions_res, audits_res) = cx
                .background_executor()
                .spawn(async move {
                    let sessions = mm.me().sessions().map_err(|e| e.to_string());
                    let audits = mm.me().audits().map_err(|e| e.to_string());
                    (sessions, audits)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this
                    .session
                    .as_ref()
                    .is_none_or(|s| s.user.id != expected_user_id)
                {
                    return;
                }
                if let Some(modal) = this.profile_modal.as_mut() {
                    modal.finish_security_load(sessions_res, audits_res);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn begin_security_edit(
        &mut self,
        section: profile::SecuritySection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(user) = self.session.as_ref().map(|s| s.user.clone()) else {
            return;
        };
        let opened = self
            .profile_modal
            .as_mut()
            .is_some_and(|modal| modal.begin_security_edit(section, &user));
        if !opened {
            return;
        }
        if section == profile::SecuritySection::Password {
            self.clear_profile_password_inputs(window, cx);
            let focus = self
                .views()
                .profile_current_password_input
                .read(cx)
                .focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(crate) fn cancel_security_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = self.profile_modal.as_mut() {
            modal.cancel_security_edit();
        }
        self.clear_profile_password_inputs(window, cx);
        cx.notify();
    }

    pub(crate) fn save_password_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let current_password = self
            .views()
            .profile_current_password_input
            .read(cx)
            .value()
            .to_string();
        let new_password = self
            .views()
            .profile_new_password_input
            .read(cx)
            .value()
            .to_string();
        let confirm_password = self
            .views()
            .profile_confirm_password_input
            .read(cx)
            .value()
            .to_string();

        let req = match self.profile_modal.as_mut() {
            Some(modal) => {
                modal.password_draft = profile::PasswordDraft {
                    current_password,
                    new_password,
                    confirm_password,
                };
                match modal.prepare_password_change(&session.user, &self.server_client_config) {
                    Ok(req) => req,
                    Err(err) => {
                        modal.error = Some(err);
                        cx.notify();
                        return;
                    }
                }
            }
            None => return,
        };
        cx.notify();

        let window_handle = window.window_handle();
        let expected_user_id = mm.user_id().to_string();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.me().update_password(&req).map_err(|e| e.to_string()) })
                .await;

            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this
                        .session
                        .as_ref()
                        .is_none_or(|s| s.user.id != expected_user_id)
                    {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            if let Some(modal) = this.profile_modal.as_mut() {
                                modal.finish_password_change_ok();
                            }
                            this.clear_profile_password_inputs(window, cx);
                            this.show_toast("Password updated", false, cx);
                        }
                        Err(err) => {
                            if let Some(modal) = this.profile_modal.as_mut() {
                                modal.finish_password_change_err(err);
                            }
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(crate) fn revoke_profile_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let expected_user_id = mm.user_id().to_string();
        let target_id = match self.profile_modal.as_mut() {
            Some(modal) => match modal.begin_revoke_session(&session_id) {
                Ok(id) => id,
                Err(err) => {
                    modal.error = Some(err);
                    cx.notify();
                    return;
                }
            },
            None => return,
        };
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.me()
                        .revoke_session(&target_id)
                        .map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this
                    .session
                    .as_ref()
                    .is_none_or(|s| s.user.id != expected_user_id)
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        if let Some(modal) = this.profile_modal.as_mut() {
                            modal.finish_revoke_session_ok(&session_id);
                        }
                        this.show_toast("Session revoked", false, cx);
                    }
                    Err(err) => {
                        if let Some(modal) = this.profile_modal.as_mut() {
                            modal.finish_revoke_session_err(err);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_user_settings(&mut self, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let expected_user_id = mm.user_id().to_string();
        self.post_overlay = None;
        self.forward_modal = None;
        self.search.dropdown_open = false;
        self.user_settings_modal = Some(settings::UserSettingsModalState::open());
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (prefs_res, user_res, config_res, license_res) = cx
                .background_executor()
                .spawn(async move {
                    let prefs = mm.me().preferences().map_err(|e| e.to_string());
                    let user = mm.me().fetch().map_err(|e| e.to_string());
                    let config = mm.client_config().map_err(|e| e.to_string());
                    let license = mm.client_license().map_err(|e| e.to_string());
                    (prefs, user, config, license)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this
                    .session
                    .as_ref()
                    .is_none_or(|s| s.user.id != expected_user_id)
                {
                    return;
                }

                let is_saving = this
                    .user_settings_modal
                    .as_ref()
                    .is_some_and(|m| m.is_saving);
                let mut refresh_err: Option<String> = None;
                let mut needs_sync = false;

                match config_res {
                    Ok(config) => {
                        if !is_saving {
                            this.server_client_config = config;
                            needs_sync = true;
                        }
                    }
                    Err(err) => {
                        refresh_err = Some(err);
                    }
                }

                match license_res {
                    Ok(license) => {
                        if !is_saving {
                            this.client_license = license;
                            needs_sync = true;
                        }
                    }
                    Err(err) if refresh_err.is_none() => {
                        refresh_err = Some(err);
                    }
                    Err(_) => {}
                }

                match prefs_res {
                    Ok(prefs) => {
                        if !is_saving {
                            this.preferences = prefs;
                            needs_sync = true;
                        }
                    }
                    Err(err) if refresh_err.is_none() => {
                        refresh_err = Some(err);
                    }
                    Err(_) => {}
                }

                if needs_sync {
                    this.sync_preferences_to_workspace(cx);
                }

                match user_res {
                    Ok(user) => {
                        if !is_saving {
                            this.apply_updated_user(user);
                            this.rebuild_active_timeline(true, cx);
                        }
                    }
                    Err(err) if refresh_err.is_none() => {
                        refresh_err = Some(err);
                    }
                    Err(_) => {}
                }

                if let Some(modal) = this.user_settings_modal.as_mut() {
                    modal.finish_refresh(refresh_err);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_timezone_search(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.timezone_search_query.clear();
        if let Some(window) = window {
            self.views()
                .timezone_search_input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn apply_user_timezone(&mut self, user_id: &str, timezone: mattermost::UserTimezone) {
        if let Some(sess) = self.session.as_mut()
            && sess.user.id == user_id
        {
            sess.user.timezone = timezone.clone();
        }
        if let Some(cache) = self.ensure_active_cache_mut()
            && let Some(u) = cache.users_by_id.get_mut(user_id)
        {
            u.timezone = timezone.clone();
        }
        if let Some(sidebar) = self.sidebar_data.as_mut()
            && let Some(u) = sidebar.users_by_id.get_mut(user_id)
        {
            u.timezone = timezone;
        }
    }

    fn apply_user_notify_props(
        &mut self,
        user_id: &str,
        notify_props: std::collections::HashMap<String, String>,
    ) {
        if let Some(sess) = self.session.as_mut()
            && sess.user.id == user_id
        {
            sess.user.notify_props = notify_props.clone();
        }
        if let Some(cache) = self.ensure_active_cache_mut()
            && let Some(u) = cache.users_by_id.get_mut(user_id)
        {
            u.notify_props = notify_props.clone();
        }
        if let Some(sidebar) = self.sidebar_data.as_mut()
            && let Some(u) = sidebar.users_by_id.get_mut(user_id)
        {
            u.notify_props = notify_props;
        }
    }

    fn apply_updated_user(&mut self, user: mattermost::MattermostUser) {
        let is_own = self
            .session
            .as_ref()
            .is_some_and(|sess| sess.user.id == user.id);
        if let Some(sess) = self.session.as_mut()
            && sess.user.id == user.id
        {
            sess.user = user.clone();
        }
        if is_own && let Some(modal) = self.profile_modal.as_mut() {
            modal.sync_draft_from_user(&user);
        }
        if let Some(cache) = self.ensure_active_cache_mut() {
            cache.users_by_id.insert(user.id.clone(), user.clone());
        }
        if let Some(sidebar) = self.sidebar_data.as_mut() {
            sidebar.users_by_id.insert(user.id.clone(), user);
        }
    }

    pub(crate) fn close_user_settings(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self
            .user_settings_modal
            .as_ref()
            .is_some_and(|modal| modal.can_close())
        {
            self.user_settings_modal = None;
            self.clear_timezone_search(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn open_deactivate_account_confirmation(&mut self, cx: &mut Context<Self>) {
        let resolved = self.advanced_settings();
        if let Some(modal) = self.user_settings_modal.as_mut()
            && modal.open_deactivate_confirmation(&resolved)
        {
            cx.notify();
        }
    }

    pub(crate) fn dismiss_deactivate_confirmation(&mut self, cx: &mut Context<Self>) {
        if let Some(modal) = self.user_settings_modal.as_mut()
            && modal.dismiss_deactivate_confirmation()
        {
            cx.notify();
        }
    }

    pub(crate) fn confirm_deactivate_account(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(modal) = self.user_settings_modal.as_mut() else {
            return;
        };
        if !modal.start_deactivating() {
            return;
        }
        cx.notify();

        let entity = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { mm.me().deactivate_account().map_err(|e| e.to_string()) })
                    .await;

                let _ = cx.update(|window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| match result {
                            Ok(()) => {
                                this.sign_out(window, cx);
                                this.login_notice =
                                    Some("Your account has been deactivated.".into());
                                cx.notify();
                            }
                            Err(err) => {
                                if let Some(modal) = this.user_settings_modal.as_mut() {
                                    modal.finish_deactivate_err(err);
                                }
                                cx.notify();
                            }
                        });
                    }
                });
            })
            .detach();
    }

    pub(crate) fn switch_user_settings_tab(
        &mut self,
        tab: settings::UserSettingsTab,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.user_settings_modal.as_mut()
            && modal.switch_tab(tab)
        {
            self.clear_timezone_search(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn edit_display_settings_section(
        &mut self,
        section: settings::DisplaySection,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let resolved = self.display_settings();
        if let Some(modal) = self.user_settings_modal.as_mut()
            && modal.begin_edit(section, &resolved)
        {
            self.clear_timezone_search(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn edit_sidebar_settings_section(
        &mut self,
        section: settings::SidebarSection,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let resolved = self.sidebar_settings();
        if let Some(modal) = self.user_settings_modal.as_mut()
            && modal.begin_edit_sidebar(section, &resolved)
        {
            self.clear_timezone_search(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn edit_notification_settings_section(
        &mut self,
        section: settings::NotificationSection,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let resolved = self.notification_settings();
        let user = self.session.as_ref().map(|s| s.user.clone());
        let Some(modal) = self.user_settings_modal.as_mut() else {
            return;
        };
        let started = match section {
            settings::NotificationSection::MentionKeywords
            | settings::NotificationSection::HighlightKeywords => {
                let Some(user) = user.as_ref() else {
                    return;
                };
                modal.begin_edit_notification_keywords(
                    section,
                    user,
                    &self.server_client_config,
                    &self.client_license,
                )
            }
            _ => modal.begin_edit_notification(section, &resolved),
        };
        if started {
            if let Some(win) = window {
                match &modal.notification_draft {
                    Some(settings::NotificationSectionDraft::MentionKeywords(d)) => {
                        let val = d.custom_keys_input.clone();
                        self.views().mention_keywords_input.update(cx, |input, cx| {
                            input.set_value(val, win, cx);
                        });
                    }
                    Some(settings::NotificationSectionDraft::HighlightKeywords(d)) => {
                        let val = d.keys_input.clone();
                        self.views()
                            .highlight_keywords_input
                            .update(cx, |input, cx| {
                                input.set_value(val, win, cx);
                            });
                    }
                    Some(settings::NotificationSectionDraft::AutomaticReplies { .. }) => {
                        let value = resolved.auto_responder_message.clone();
                        self.views()
                            .auto_responder_message_input
                            .update(cx, |state, cx| state.set_value(value, win, cx));
                    }
                    _ => {}
                }
                self.clear_timezone_search(Some(win), cx);
            } else {
                self.clear_timezone_search(None, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn update_notification_settings_draft(
        &mut self,
        draft: settings::NotificationSectionDraft,
        cx: &mut Context<Self>,
    ) {
        if self.user_settings_modal.is_some() {
            let synced = match draft {
                settings::NotificationSectionDraft::MentionKeywords(mut d) => {
                    d.custom_keys_input = self
                        .views()
                        .mention_keywords_input
                        .read(cx)
                        .value()
                        .to_string();
                    settings::NotificationSectionDraft::MentionKeywords(d)
                }
                settings::NotificationSectionDraft::HighlightKeywords(mut d) => {
                    d.keys_input = self
                        .views()
                        .highlight_keywords_input
                        .read(cx)
                        .value()
                        .to_string();
                    settings::NotificationSectionDraft::HighlightKeywords(d)
                }
                other => other,
            };
            if let Some(modal) = self.user_settings_modal.as_mut() {
                modal.set_notification_draft(synced);
            }
            cx.notify();
        }
    }

    pub(crate) fn edit_advanced_settings_section(
        &mut self,
        section: settings::AdvancedSection,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let resolved = self.advanced_settings();
        if let Some(modal) = self.user_settings_modal.as_mut()
            && modal.begin_edit_advanced(section, &resolved)
        {
            self.clear_timezone_search(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn update_display_settings_draft(
        &mut self,
        draft: settings::DisplaySectionDraft,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.user_settings_modal.as_mut() {
            modal.set_draft(draft);
            cx.notify();
        }
    }

    pub(crate) fn update_sidebar_settings_draft(
        &mut self,
        draft: settings::SidebarSectionDraft,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.user_settings_modal.as_mut() {
            modal.set_sidebar_draft(draft);
            cx.notify();
        }
    }

    pub(crate) fn update_advanced_settings_draft(
        &mut self,
        draft: settings::AdvancedSectionDraft,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.user_settings_modal.as_mut() {
            modal.set_advanced_draft(draft);
            cx.notify();
        }
    }

    pub(crate) fn save_notification_settings_section(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let resolved = self.notification_settings();
        let mention_input_val = self
            .views()
            .mention_keywords_input
            .read(cx)
            .value()
            .to_string();
        let highlight_input_val = self
            .views()
            .highlight_keywords_input
            .read(cx)
            .value()
            .to_string();

        let mut notify_props = session.user.notify_props.clone();
        let Some(modal) = self.user_settings_modal.as_mut() else {
            return;
        };
        if let Some(draft) = modal.notification_draft.as_mut() {
            match draft {
                settings::NotificationSectionDraft::MentionKeywords(d) => {
                    d.custom_keys_input = mention_input_val;
                }
                settings::NotificationSectionDraft::HighlightKeywords(d) => {
                    d.keys_input = highlight_input_val;
                }
                _ => {}
            }
        }

        let pending = match modal.prepare_notification_save(
            &session.user,
            &resolved,
            &mut self.preferences,
            &mut notify_props,
        ) {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(validation_err) => {
                modal.error = Some(validation_err);
                cx.notify();
                return;
            }
        };

        self.apply_user_notify_props(&session.user.id, notify_props);
        self.finalize_settings_save(session, pending, window, cx);
    }

    pub(crate) fn cancel_settings_edit(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.user_settings_modal.as_mut() {
            modal.cancel_edit();
            self.clear_timezone_search(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn save_display_settings_section(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let resolved = self.display_settings();
        let mut user_timezone = session.user.timezone.clone();
        let Some(pending) = self.user_settings_modal.as_mut().and_then(|modal| {
            modal.prepare_save(
                &session.user.id,
                &resolved,
                &mut self.preferences,
                &mut user_timezone,
            )
        }) else {
            return;
        };

        if let settings::PendingSettingsSave::Timezone(_) = &pending {
            self.apply_user_timezone(&session.user.id, user_timezone);
        }
        self.finalize_settings_save(session, pending, window, cx);
    }

    pub(crate) fn save_sidebar_settings_section(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(pending) = self
            .user_settings_modal
            .as_mut()
            .and_then(|modal| modal.prepare_sidebar_save(&session.user.id, &mut self.preferences))
        else {
            return;
        };

        self.finalize_settings_save(session, pending, window, cx);
    }

    pub(crate) fn save_advanced_settings_section(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(pending) = self
            .user_settings_modal
            .as_mut()
            .and_then(|modal| modal.prepare_advanced_save(&session.user.id, &mut self.preferences))
        else {
            return;
        };

        self.finalize_settings_save(session, pending, window, cx);
    }

    fn finalize_settings_save(
        &mut self,
        _session: mattermost::LoginSuccess,
        pending: settings::PendingSettingsSave,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.clear_timezone_search(window, cx);
        let clears_previews = pending.clears_image_preview_overrides();
        if clears_previews && let Some(cache) = self.ensure_active_cache_mut() {
            cache.image_preview_overrides.clear();
        }
        self.sync_preferences_to_workspace(cx);
        if clears_previews {
            self.ensure_active_thread_image_previews(cx);
        }
        self.spawn_pending_settings_save(pending, cx);
    }

    fn spawn_pending_settings_save(
        &mut self,
        pending: settings::PendingSettingsSave,
        cx: &mut Context<Self>,
    ) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let expected_user_id = mm.user_id().to_string();
        let pending_for_task = pending.clone();
        cx.spawn(async move |this, cx| {
            enum SaveOutcome {
                Preferences,
                Timezone(mattermost::MattermostUser),
                NotifyProps(mattermost::MattermostUser, Option<mattermost::UserStatus>),
            }

            let result: Result<SaveOutcome, String> = cx
                .background_executor()
                .spawn(async move {
                    match pending_for_task {
                        settings::PendingSettingsSave::Preferences(pref_pending) => {
                            mm.me()
                                .save_preferences(&pref_pending.payload)
                                .map_err(|e| e.to_string())?;
                            Ok(SaveOutcome::Preferences)
                        }
                        settings::PendingSettingsSave::Timezone(tz_pending) => {
                            let updated = mm
                                .me()
                                .patch_timezone(&tz_pending.payload)
                                .map_err(|e| e.to_string())?;
                            Ok(SaveOutcome::Timezone(updated))
                        }
                        settings::PendingSettingsSave::NotifyProps(np_pending) => {
                            let updated = mm
                                .me()
                                .patch_notify_props(&np_pending.updates)
                                .map_err(|e| e.to_string())?;
                            let refreshed_status = if np_pending.refresh_own_status {
                                mm.users()
                                    .statuses(&[mm.user_id().to_string()])
                                    .ok()
                                    .and_then(|mut statuses| statuses.pop())
                            } else {
                                None
                            };
                            Ok(SaveOutcome::NotifyProps(updated, refreshed_status))
                        }
                        settings::PendingSettingsSave::EmailNotifications(email_pending) => {
                            let pref_payload = email_pending
                                .preference_save
                                .as_ref()
                                .map(|p| p.payload.as_slice());
                            let updated = settings::execute_email_notifications_save(
                                pref_payload,
                                &email_pending.notify_props_save.updates,
                                |prefs| mm.me().save_preferences(prefs),
                                |updates| mm.me().patch_notify_props(updates),
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(SaveOutcome::NotifyProps(updated, None))
                        }
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this
                    .session
                    .as_ref()
                    .is_none_or(|s| s.user.id != expected_user_id)
                {
                    return;
                }

                match result {
                    Ok(SaveOutcome::Preferences) => {
                        if let Some(modal) = this.user_settings_modal.as_mut() {
                            modal.finish_save_ok();
                        }
                        cx.notify();
                    }
                    Ok(SaveOutcome::Timezone(updated_user)) => {
                        this.apply_updated_user(updated_user);
                        if let Some(modal) = this.user_settings_modal.as_mut() {
                            modal.finish_save_ok();
                        }
                        this.rebuild_active_timeline(true, cx);
                        cx.notify();
                    }
                    Ok(SaveOutcome::NotifyProps(updated_user, refreshed_status)) => {
                        this.apply_updated_user(updated_user);
                        if let Some(status) = refreshed_status {
                            this.own_status = Some(status.status.clone());
                            if let Some(sidebar) = this.sidebar_data.as_mut() {
                                sidebar
                                    .statuses_by_user_id
                                    .insert(status.user_id, status.status);
                            }
                            this.sync_active_runtime_state();
                        }
                        if let Some(modal) = this.user_settings_modal.as_mut() {
                            modal.finish_save_ok();
                        }
                        this.rebuild_active_timeline(true, cx);
                        cx.notify();
                    }
                    Err(err) => {
                        let mut rolled_back_tz = this
                            .session
                            .as_ref()
                            .map(|s| s.user.timezone.clone())
                            .unwrap_or_default();
                        let mut rolled_back_notify_props = this
                            .session
                            .as_ref()
                            .map(|s| s.user.notify_props.clone())
                            .unwrap_or_default();
                        if let Some(modal) = this.user_settings_modal.as_mut() {
                            modal.finish_save_err_with_notify_props(
                                err.clone(),
                                &mut this.preferences,
                                &mut rolled_back_tz,
                                &mut rolled_back_notify_props,
                                &pending,
                            );
                        } else {
                            pending.rollback_with_notify_props(
                                &mut this.preferences,
                                &mut rolled_back_tz,
                                &mut rolled_back_notify_props,
                            );
                        }
                        match &pending {
                            settings::PendingSettingsSave::Timezone(_) => {
                                this.apply_user_timezone(&expected_user_id, rolled_back_tz);
                            }
                            settings::PendingSettingsSave::NotifyProps(_)
                            | settings::PendingSettingsSave::EmailNotifications(_) => {
                                this.apply_user_notify_props(
                                    &expected_user_id,
                                    rolled_back_notify_props,
                                );
                            }
                            settings::PendingSettingsSave::Preferences(_) => {}
                        }
                        this.sync_preferences_to_workspace(cx);
                        this.show_toast(format!("Failed to save setting: {err}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn submit_forward_post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mm) = self.server_session() else {
            return;
        };
        let Some(modal) = self.forward_modal.as_mut() else {
            return;
        };
        let Some(target_channel_id) = modal.selected_channel_id.clone() else {
            modal.error = Some("Select a channel or person to forward to.".into());
            cx.notify();
            return;
        };
        if modal.is_submitting {
            return;
        }
        modal.is_submitting = true;
        modal.error = None;

        let post_id = modal.post_id.clone();
        let comment = self
            .views()
            .forward_comment_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let permalink = mm.post_permalink(self.current_team_name(), &post_id);
        let message = if comment.is_empty() {
            permalink
        } else {
            format!("{comment}\n\n{permalink}")
        };
        self.views()
            .forward_comment_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();

        let request = mattermost::CreatePostRequest {
            channel_id: target_channel_id.clone(),
            message,
            root_id: None,
            file_ids: Vec::new(),
            metadata: None,
        };

        let server_id = self.server_runtime.active_server_id();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.posts().create(&request).map_err(|e| e.to_string()) })
                .await;

            let _ = this.update(cx, |this, cx| match result {
                Ok(created) => {
                    this.forward_modal = None;
                    if let Some(sid) = server_id.as_ref()
                        && let Some(server_cache) = this.workspace_caches.get_mut(sid)
                        && let Some(cache) = server_cache.chat_caches.get_mut(&target_channel_id)
                    {
                        cache
                            .posts_by_id
                            .insert(created.id.clone(), created.clone());
                        if !cache.chronological_ids.contains(&created.id) {
                            cache.chronological_ids.push(created.id);
                        }
                    }
                    if this.server_runtime.active_server_id() == server_id
                        && this.selected_channel_id.as_deref() == Some(target_channel_id.as_str())
                    {
                        this.rebuild_active_timeline(false, cx);
                    }
                    this.show_toast("Message forwarded", false, cx);
                }
                Err(err) => {
                    if let Some(modal) = &mut this.forward_modal {
                        modal.is_submitting = false;
                        modal.error = Some(err.into());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn is_non_modal_text_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.views()
            .server_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            || self
                .views()
                .login_id_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .password_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .filter_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .channel_composer
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .thread_composer
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .channel_composer
                .emoji_query_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .thread_composer
                .emoji_query_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .channel_composer
                .gif_query_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .thread_composer
                .gif_query_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .post_emoji_query_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .views()
                .search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn build_key_dispatch_context(
        &self,
        window: &Window,
        cx: &App,
    ) -> shortcuts::MainWindowKeyContext {
        let active_modal = if self.close_lifecycle.dialog().is_some() {
            Some(shortcuts::ActiveModal::CloseDialog)
        } else if self.desktop_settings_modal.is_open {
            Some(shortcuts::ActiveModal::DesktopSettings)
        } else if self.server_confirm_action.is_some() {
            Some(shortcuts::ActiveModal::ServerConfirm)
        } else if self.edit_server_form.is_modal_open {
            Some(shortcuts::ActiveModal::EditServer)
        } else if self.add_server_form.is_modal_open {
            Some(shortcuts::ActiveModal::AddServer)
        } else if self.profile_modal.is_some() {
            Some(shortcuts::ActiveModal::Profile)
        } else if self.user_settings_modal.is_some() {
            Some(shortcuts::ActiveModal::UserSettings)
        } else if self.custom_status_modal.is_some() {
            Some(shortcuts::ActiveModal::CustomStatus)
        } else if self.account_menu.ooo_reset_modal.is_some() {
            Some(shortcuts::ActiveModal::OooReset)
        } else if self.account_menu.dnd_custom_modal.is_some() {
            Some(shortcuts::ActiveModal::DndCustom)
        } else if self.forward_modal.is_some() {
            Some(shortcuts::ActiveModal::Forward)
        } else {
            None
        };

        let active_dismissable = if self.server_switcher.is_open {
            Some(shortcuts::DismissableSurface::ServerSwitcher)
        } else if self.account_menu.is_open {
            Some(shortcuts::DismissableSurface::AccountMenu)
        } else if self.post_overlay.is_some() {
            Some(shortcuts::DismissableSurface::PostOverlay)
        } else if self.views().channel_composer.active_popover.is_some()
            || self.views().thread_composer.active_popover.is_some()
        {
            Some(shortcuts::DismissableSurface::ComposerPopover)
        } else if self.search.dropdown_open {
            Some(shortcuts::DismissableSurface::SearchDropdown)
        } else if self.search.mode != search::RhsMode::Closed
            || self.active_thread_root_id().is_some()
        {
            Some(shortcuts::DismissableSurface::RightHandSidebar)
        } else {
            None
        };

        let signed_in = self.session.is_some();
        shortcuts::MainWindowKeyContext {
            signed_in,
            active_modal,
            server_switcher_open: self.server_switcher.is_open,
            active_dismissable,
            text_input_focused: signed_in
                && active_modal.is_none()
                && self.is_non_modal_text_input_focused(window, cx),
            has_active_shortcut_post: self.active_shortcut_post_id().is_some(),
            quick_reactions_enabled: signed_in && self.display_settings().quick_reactions_active(),
            is_on_last_tab: self.is_on_last_tab(),
        }
    }

    fn handle_key_action(
        &mut self,
        action: shortcuts::KeyAction,
        ks: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use shortcuts::{ActiveModal, DismissableSurface, KeyAction, PostKeyAction};
        match action {
            KeyAction::Quit => self.quit_immediately(Some(window), cx),
            KeyAction::Zoom(zoom_shortcut) => {
                let active_handle = window.window_handle();
                self.apply_zoom_shortcut(zoom_shortcut, Some(window), active_handle, cx);
            }
            KeyAction::ToggleFullscreen => window.toggle_fullscreen(),
            KeyAction::OpenDesktopSettings => self.open_desktop_settings(cx),
            KeyAction::CloseDesktopSettings => self.close_desktop_settings(cx),
            KeyAction::DismissModal(modal) => match modal {
                ActiveModal::CloseDialog => self.cancel_close_dialog(cx),
                ActiveModal::DesktopSettings => self.close_desktop_settings(cx),
                ActiveModal::ServerConfirm => self.close_server_confirm_modal(cx),
                ActiveModal::EditServer => self.close_edit_server_modal(cx),
                ActiveModal::AddServer => self.close_add_server_modal(cx),
                ActiveModal::Profile => {
                    if let Some(m) = self.profile_modal.as_ref() {
                        if m.expanded_section.is_some() && !m.is_busy() {
                            self.cancel_profile_edit(cx);
                        } else if m.expanded_security_section.is_some() && !m.is_busy() {
                            self.cancel_security_edit(window, cx);
                        } else {
                            self.close_profile_modal(window, cx);
                        }
                    }
                }
                ActiveModal::UserSettings => {
                    if let Some(m) = self.user_settings_modal.as_ref() {
                        if m.confirm_deactivate_account {
                            self.dismiss_deactivate_confirmation(cx);
                        } else {
                            self.close_user_settings(Some(window), cx);
                        }
                    }
                }
                ActiveModal::CustomStatus => {
                    if let Some(m) = self.custom_status_modal.as_mut() {
                        if m.emoji_picker_open {
                            m.emoji_picker_open = false;
                            cx.notify();
                        } else if m.expiry_menu_open {
                            m.expiry_menu_open = false;
                            cx.notify();
                        } else {
                            self.close_custom_status_modal(cx);
                        }
                    }
                }
                ActiveModal::OooReset => {
                    self.account_menu.cancel_ooo_reset();
                    cx.notify();
                }
                ActiveModal::DndCustom => {
                    self.account_menu.close_dnd_custom_modal();
                    cx.notify();
                }
                ActiveModal::Forward => self.close_forward_modal(cx),
            },
            KeyAction::ToggleServerSwitcher => {
                self.server_switcher.toggle_with_active(
                    self.server_runtime.active_server_index(),
                    self.server_runtime.len(),
                );
                cx.notify();
            }
            KeyAction::SwitchServer(number) => self.switch_to_server_by_number(number, window, cx),
            KeyAction::ServerSwitcherKey => {
                match self.server_switcher.handle_key_down(
                    &ks.key,
                    ks.modifiers.modified(),
                    &self.server_runtime,
                ) {
                    servers::ServerSwitcherKeyAction::Handled => cx.notify(),
                    servers::ServerSwitcherKeyAction::SwitchToServer(server_id) => {
                        self.switch_to_server(server_id, window, cx);
                        cx.notify();
                    }
                    servers::ServerSwitcherKeyAction::Ignored => {}
                }
            }
            KeyAction::CloseMainWindow => {
                if self.request_main_window_close(Some(window), cx) {
                    window.remove_window();
                }
            }
            KeyAction::NewTab => self.open_new_tab(window, cx),
            KeyAction::NewWindow => self.pop_out_active_channel(window, cx),
            KeyAction::CloseActiveTab => self.close_active_tab(window, cx),
            KeyAction::NextTab => self.cycle_tab(1, window, cx),
            KeyAction::PreviousTab => self.cycle_tab(-1, window, cx),
            KeyAction::SwitchTab(number) => self.switch_to_tab_by_number(number, window, cx),
            KeyAction::ReloadView => self.reload_active_view(cx),
            KeyAction::HardReloadView => self.hard_reload_active_view(cx),
            KeyAction::FocusChannelFilter => {
                self.views()
                    .filter_input
                    .update(cx, |state, cx| state.focus(window, cx));
            }
            KeyAction::OpenSearch => self.open_search(Some(window), cx),
            KeyAction::ToggleRecentMentions => self.toggle_recent_mentions(Some(window), cx),
            KeyAction::ToggleFormattingBar => {
                let thread_focused = self.active_thread_root_id().is_some()
                    && self
                        .views()
                        .thread_composer
                        .input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window);
                if thread_focused {
                    self.views_mut().thread_composer.show_formatting =
                        !self.views().thread_composer.show_formatting;
                } else {
                    self.views_mut().channel_composer.show_formatting =
                        !self.views().channel_composer.show_formatting;
                }
                cx.notify();
            }
            KeyAction::DismissSurface(surface) => match surface {
                DismissableSurface::ServerSwitcher => {
                    self.server_switcher.close();
                    cx.notify();
                }
                DismissableSurface::AccountMenu => self.close_account_menu(cx),
                DismissableSurface::PostOverlay => self.close_post_overlay(cx),
                DismissableSurface::ComposerPopover => {
                    self.views_mut().channel_composer.active_popover = None;
                    self.views_mut().thread_composer.active_popover = None;
                    cx.notify();
                }
                DismissableSurface::SearchDropdown => self.close_search_dropdown(cx),
                DismissableSurface::RightHandSidebar => self.close_rhs(cx),
            },
            KeyAction::PostAction(post_action) => {
                let Some(post_id) = self.active_shortcut_post_id() else {
                    return;
                };
                match post_action {
                    PostKeyAction::Reply => self.reply_to_post(post_id, Some(window), cx),
                    PostKeyAction::Forward => self.open_forward_modal(post_id, Some(window), cx),
                    PostKeyAction::MarkUnread => {
                        self.close_post_overlay(cx);
                        self.mark_post_as_unread(post_id, cx);
                    }
                    PostKeyAction::ToggleSave => {
                        self.close_post_overlay(cx);
                        self.toggle_save_post(post_id, cx);
                    }
                    PostKeyAction::TogglePin => {
                        self.close_post_overlay(cx);
                        self.toggle_pin_post(post_id, cx);
                    }
                    PostKeyAction::CopyLink => {
                        self.close_post_overlay(cx);
                        self.copy_post_link(post_id, cx);
                    }
                    PostKeyAction::CopyText => {
                        self.close_post_overlay(cx);
                        self.copy_post_text(post_id, cx);
                    }
                    PostKeyAction::OpenEmojiPicker | PostKeyAction::OpenActionMenu => {
                        let kind = if matches!(post_action, PostKeyAction::OpenEmojiPicker) {
                            chat::PostOverlayKind::EmojiPicker
                        } else {
                            chat::PostOverlayKind::ActionMenu
                        };
                        let row_key = self
                            .hovered_post_key
                            .clone()
                            .unwrap_or_else(|| format!("chat:{post_id}"));
                        let channel_id = self
                            .find_post(&post_id)
                            .map(|p| p.channel_id.clone())
                            .or_else(|| self.selected_channel_id.clone())
                            .unwrap_or_default();
                        let anchor = point(window.bounds().size.width - px(48.), px(140.));
                        self.open_post_overlay(
                            post_id,
                            row_key,
                            channel_id,
                            kind,
                            anchor,
                            Some(window),
                            cx,
                        );
                    }
                    PostKeyAction::QuickReaction(idx) => {
                        if let Some(emoji) = self.quick_reaction_emojis.get(idx).cloned() {
                            self.close_post_overlay(cx);
                            self.toggle_post_reaction(post_id, emoji, cx);
                        }
                    }
                }
            }
            KeyAction::ClosePopoutWindow
            | KeyAction::ReloadPopout { .. }
            | KeyAction::DismissPopoutMenu
            | KeyAction::DismissPopoutInlineRhs => {}
        }
    }

    fn active_shortcut_post_id(&self) -> Option<String> {
        if let Some(overlay) = &self.post_overlay {
            return Some(overlay.post_id.clone());
        }
        self.hovered_post_key
            .as_deref()
            .and_then(|k| k.split_once(':'))
            .map(|(_, id)| id.to_string())
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main_for_close_left = cx.entity().downgrade();
        let main_for_close_right = cx.entity().downgrade();
        let show_app_menu_button =
            self.title_bar_menu_mode(window) == app_menu::TitleBarMenuMode::CustomTitleBarButton;
        let muted = cx.theme().muted_foreground;
        let hover_bg = cx.theme().secondary_hover;
        let close_action = |weak: WeakEntity<Self>| {
            move |window: &mut Window, cx: &mut App| {
                let should_close = weak
                    .update(cx, |this, cx| {
                        this.request_main_window_close(Some(window), cx)
                    })
                    .unwrap_or(false);
                if should_close {
                    window.remove_window();
                }
            }
        };

        TitleBar::new().window_controls(false).child(
            div()
                .h_flex()
                .w_full()
                .min_w_0()
                .h_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .h_flex()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .items_center()
                        .child(icons::render_window_controls(
                            icons::WindowControlSide::Left,
                            "main-win-ctrl-left",
                            window,
                            cx,
                            close_action(main_for_close_left),
                        ))
                        .when(show_app_menu_button, |this| {
                            this.child(
                                div()
                                    .id("app-menu-button")
                                    .flex()
                                    .flex_shrink_0()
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        if let Some(views) = this.main_views.as_mut() {
                                            views.app_menu_ui.reset_alt_tracker();
                                        }
                                        this.open_main_app_menu(window, cx);
                                    }))
                                    .child(icons::icon_px(
                                        gpui_kit::assets::IconName::EllipsisVertical,
                                        15.,
                                        muted,
                                        cx,
                                    )),
                            )
                        })
                        .child(servers::render_server_switcher_button(self, cx))
                        .when(self.session.is_some(), |this| {
                            this.child(servers::render_tab_bar(self, cx))
                        }),
                )
                .child(icons::render_window_controls(
                    icons::WindowControlSide::Right,
                    "main-win-ctrl-right",
                    window,
                    cx,
                    close_action(main_for_close_right),
                )),
        )
    }

    fn render_login(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .w(zoom::rem(400.))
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
                    .gap_3()
                    .child(icons::app_emblem(36.))
                    .child(
                        div()
                            .v_flex()
                            .gap_0p5()
                            .child(Label::new("ChotaMatter").text_xl().font_semibold())
                            .child(
                                Label::new("Sign in with your Mattermost credentials")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .map(|this| match self.server_runtime.active_server() {
                Some(server) => {
                    let server_id = servers::ServerId(server.id.clone());
                    let display_name = if server.name.is_empty() {
                        server.url.clone()
                    } else {
                        server.name.clone()
                    };
                    let url = server.url.clone();
                    this.child(
                        div()
                            .v_flex()
                            .gap_1()
                            .p_3()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary)
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        Label::new("Server")
                                            .text_xs()
                                            .font_medium()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .child(
                                        Button::new("login-edit-server")
                                            .ghost()
                                            .xsmall()
                                            .label("Edit server")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_edit_server_modal(&server_id, window, cx);
                                            })),
                                    ),
                            )
                            .child(Label::new(display_name).text_sm().font_semibold())
                            .child(
                                Label::new(url)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                }
                None => this.child(
                    div()
                        .v_flex()
                        .gap_1p5()
                        .child(Label::new("Server URL").text_sm().font_medium())
                        .child(Input::new(&self.views().server_input).disabled(self.is_loading)),
                ),
            })
            .child(
                div()
                    .v_flex()
                    .gap_1p5()
                    .child(Label::new("Email or Username").text_sm().font_medium())
                    .child(Input::new(&self.views().login_id_input).disabled(self.is_loading)),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1p5()
                    .child(Label::new("Password").text_sm().font_medium())
                    .child(
                        Input::new(&self.views().password_input)
                            .disabled(self.is_loading)
                            .suffix(
                                Button::new("toggle-password")
                                    .ghost()
                                    .xsmall()
                                    .label(if self.password_visible {
                                        "Hide"
                                    } else {
                                        "Show"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.password_visible = !this.password_visible;
                                        let masked = !this.password_visible;
                                        if let Some(views) = this.main_views.as_ref() {
                                            views.password_input.update(cx, |state, cx| {
                                                state.set_masked(masked, window, cx);
                                            });
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .when_some(self.login_notice.as_ref(), |this, notice| {
                this.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().secondary)
                        .child(
                            Label::new(notice.clone())
                                .text_sm()
                                .text_color(cx.theme().foreground),
                        ),
                )
            })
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
                    .label(if self.is_restoring_session {
                        "Restoring Session..."
                    } else if self.is_loading {
                        "Signing In..."
                    } else {
                        "Sign In"
                    })
                    .disabled(self.is_loading || self.is_restoring_session)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_login(window, cx))),
            )
    }
}

impl Render for LoginApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.main_views.is_none() {
            return div().into_any_element();
        }
        window.set_rem_size(px(self.desktop.rem_size_px()));
        self.window_is_active = window.is_window_active();
        if self.session.is_some() {
            self.sync_composer_drafts(window, cx);
        }

        let menu_mode = self.title_bar_menu_mode(window);
        let show_alt_menu_bar = self.views().app_menu_ui.is_menu_bar_visible(menu_mode);

        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .on_mouse_move(cx.listener(|this, _event: &MouseMoveEvent, window, cx| {
                this.schedule_url_preview_unhover_check(window, cx);
            }))
            .on_modifiers_changed(cx.listener(
                move |this, event: &ModifiersChangedEvent, window, cx| {
                    let other_held =
                        event.control || event.shift || event.platform || event.function;
                    let Some(action) = this.main_views.as_mut().map(|views| {
                        views
                            .app_menu_ui
                            .handle_modifiers_changed(event.alt, other_held, menu_mode)
                    }) else {
                        return;
                    };
                    match action {
                        app_menu::AltMenuAction::None => {}
                        app_menu::AltMenuAction::OpenPopupMenu => {
                            this.open_main_app_menu(window, cx);
                        }
                        app_menu::AltMenuAction::ShowMenuBar
                        | app_menu::AltMenuAction::HideMenuBar => {
                            cx.notify();
                        }
                    }
                },
            ))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if let Some(views) = this.main_views.as_mut() {
                    views.app_menu_ui.handle_key_down(&event.keystroke.key);
                }
                let ctx = this.build_key_dispatch_context(window, cx);
                let input = shortcuts::KeyInput::from_gpui(&event.keystroke);
                if let Some(action) =
                    shortcuts::resolve_key(&input, shortcuts::KeyDispatchContext::Main(ctx))
                {
                    this.handle_key_action(action, &event.keystroke, window, cx);
                } else if event.keystroke.key == "escape"
                    && this.main_views.as_mut().is_some_and(|views| {
                        views.app_menu_ui.is_menu_bar_visible(menu_mode)
                            && views.app_menu_ui.dismiss_menu_bar()
                    })
                {
                    cx.notify();
                }
            }))
            .child(zoom::fixed_rem_size(self.render_title_bar(window, cx)))
            .when(show_alt_menu_bar, |this| {
                this.child(zoom::fixed_rem_size(
                    div()
                        .id("alt-app-menu-bar")
                        .h_flex()
                        .w_full()
                        .h(px(28.))
                        .px_1()
                        .items_center()
                        .bg(cx.theme().title_bar)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(self.views().app_menu_bar.clone()),
                ))
            })
            .map(|this| {
                if let Some(incompat) = self.server_runtime.incompatible_active_view() {
                    this.child(servers::render_incompatible_error_view(self, &incompat, cx))
                } else if let Some(conn_err) = self.server_runtime.connection_error_active_view() {
                    this.child(servers::render_connection_error_view(self, &conn_err, cx))
                } else if let Some(loading) = self.server_runtime.loading_active_view() {
                    this.child(servers::render_loading_screen(self, &loading, cx))
                } else {
                    let this = if let Some(banner) = self.server_runtime.connection_retry_banner() {
                        this.child(servers::render_connection_retry_banner(self, &banner, cx))
                    } else {
                        this
                    };
                    match &self.session {
                        Some(session) => {
                            let session = session.clone();
                            this.child(search::render_top_nav_bar(self, &session, cx))
                                .child(sidebar::render_workspace(self, &session, cx))
                        }
                        None => this.child(
                            div()
                                .v_flex()
                                .flex_1()
                                .w_full()
                                .items_center()
                                .justify_center()
                                .p_6()
                                .map(|container| {
                                    if self.server_runtime.is_empty() && !self.is_restoring_session
                                    {
                                        container
                                            .child(servers::render_add_server_onboarding(self, cx))
                                    } else {
                                        container.child(self.render_login(cx))
                                    }
                                }),
                        ),
                    }
                }
            })
            .when(self.search.dropdown_open, |this| {
                if let Some(session) = self.session.as_ref() {
                    this.child(search::render_search_popover(self, session, cx))
                } else {
                    this
                }
            })
            .when(self.account_menu.is_open, |this| {
                if let Some(session) = self.session.as_ref() {
                    this.child(account::render_account_menu_popover(self, session, cx))
                } else {
                    this
                }
            })
            .when_some(
                self.account_menu.dnd_custom_modal.as_ref(),
                |this, modal| this.child(account::render_dnd_custom_time_modal(self, modal, cx)),
            )
            .when_some(self.account_menu.ooo_reset_modal.as_ref(), |this, modal| {
                this.child(account::render_ooo_reset_confirm_modal(self, modal, cx))
            })
            .when_some(self.post_overlay.as_ref(), |this, overlay| {
                this.child(chat::render_post_overlay(self, overlay, cx))
            })
            .when_some(self.user_settings_modal.as_ref(), |this, modal| {
                this.child(settings::render_user_settings_modal(self, modal, cx))
            })
            .when_some(self.custom_status_modal.as_ref(), |this, modal| {
                this.child(custom_status::render_custom_status_modal(self, modal, cx))
            })
            .when_some(self.profile_modal.as_ref(), |this, modal| {
                this.child(profile::render_profile_modal(self, modal, cx))
            })
            .when_some(self.forward_modal.as_ref(), |this, modal| {
                this.child(chat::render_forward_modal(self, modal, cx))
            })
            .when(self.server_switcher.is_open, |this| {
                this.child(servers::render_server_switcher_dropdown(self, cx))
            })
            .when(self.add_server_form.is_modal_open, |this| {
                this.child(servers::render_add_server_modal(self, cx))
            })
            .when(self.edit_server_form.is_modal_open, |this| {
                this.child(servers::render_edit_server_modal(self, cx))
            })
            .when_some(self.server_confirm_action.as_ref(), |this, action| {
                this.child(servers::render_server_confirm_modal(self, action, cx))
            })
            .when(self.desktop_settings_modal.is_open, |this| {
                this.child(desktop_settings::render_desktop_settings_modal(self, cx))
            })
            .when_some(self.close_lifecycle.dialog().copied(), |this, dialog| {
                this.child(close_lifecycle::render_close_dialog_modal(&dialog, cx))
            })
            .when_some(self.url_preview.visible_url(), |this, url| {
                this.child(links::render_url_preview_overlay(url, cx))
            })
            .when_some(self.toast_message.as_ref(), |this, (msg, is_error, _)| {
                this.child(chat::render_toast(msg.clone(), *is_error, cx))
            })
            .into_any_element()
    }
}

fn window_bounds_for_mode(
    initial_rect: Bounds<Pixels>,
    mode: window_bounds::StartupWindowMode,
) -> WindowBounds {
    if cfg!(target_os = "windows") {
        match mode {
            window_bounds::StartupWindowMode::Windowed => WindowBounds::Windowed(initial_rect),
            window_bounds::StartupWindowMode::Maximized => WindowBounds::Maximized(initial_rect),
            window_bounds::StartupWindowMode::Fullscreen => WindowBounds::Fullscreen(initial_rect),
        }
    } else {
        // Wayland/X11 and macOS apply maximize/fullscreen cleanly post-open without
        // double-toggling X11 hints or hitting pre-orderFront zoom issues on macOS.
        WindowBounds::Windowed(initial_rect)
    }
}

fn apply_post_open_window_mode(window: &mut Window, mode: window_bounds::StartupWindowMode) {
    match window_bounds::should_apply_post_open_mode(
        mode,
        window.is_maximized(),
        window.is_fullscreen(),
    ) {
        Some(window_bounds::PostOpenWindowAction::Maximize) => {
            window.zoom_window();
        }
        Some(window_bounds::PostOpenWindowAction::Fullscreen) => {
            window.toggle_fullscreen();
        }
        None => {}
    }
}

fn snapshot_window_bounds(window: &Window) -> window_bounds::WindowBoundsSnapshot {
    let raw = window.window_bounds();
    let is_fullscreen = window.is_fullscreen() || matches!(raw, WindowBounds::Fullscreen(_));
    let is_maximized = window.is_maximized() || matches!(raw, WindowBounds::Maximized(_));
    let rect = raw.get_bounds();
    window_bounds::WindowBoundsSnapshot {
        x: f32::from(rect.origin.x).round() as i32,
        y: f32::from(rect.origin.y).round() as i32,
        width: f32::from(rect.size.width).round().max(0.0) as u32,
        height: f32::from(rect.size.height).round().max(0.0) as u32,
        is_maximized,
        is_fullscreen,
    }
}

fn display_rects(cx: &App) -> Vec<window_bounds::DisplayRect> {
    cx.displays()
        .into_iter()
        .map(|display| {
            let b = display.bounds();
            window_bounds::DisplayRect {
                x: f32::from(b.origin.x).round() as i32,
                y: f32::from(b.origin.y).round() as i32,
                width: f32::from(b.size.width).round().max(0.0) as u32,
                height: f32::from(b.size.height).round().max(0.0) as u32,
            }
        })
        .collect()
}

fn main() {
    let cli = match desktop::parse_cli_args(std::env::args_os()) {
        desktop::CliOutcome::Run(cli) => cli,
        desktop::CliOutcome::Exit { output, code } => {
            if code == 0 {
                print!("{output}");
            } else {
                eprint!("{output}");
            }
            std::process::exit(code);
        }
    };

    let data_dir = match desktop::DataDir::resolve(cli.data_dir.as_deref()) {
        Ok(dir) => Some(dir),
        Err(err) => {
            eprintln!("Warning: failed to resolve data directory: {err}");
            None
        }
    };
    let (mut desktop_lifecycle, desktop_warning) =
        desktop::DesktopLifecycle::load_or_default(data_dir, &cli);
    if let Some(warning) = desktop_warning {
        eprintln!("Warning: failed to load desktop settings: {warning}");
    }

    let mut instance_rx = None;
    let instance_guard = if let Some(dir) = desktop_lifecycle.data_dir() {
        let message = single_instance::message_for_deep_link(desktop_lifecycle.pending_deep_link());
        match single_instance::acquire(dir, message) {
            Ok(single_instance::AcquireOutcome::Primary { guard, rx }) => {
                instance_rx = Some(rx);
                Some(guard)
            }
            Ok(single_instance::AcquireOutcome::SecondaryNotified) => {
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("Warning: failed to initialize single-instance lock: {err}");
                None
            }
        }
    } else {
        None
    };

    match autostart::SystemAutoLaunch::for_current_exe() {
        Ok(auto_launch) => {
            if let Err(warning) = desktop_lifecycle.refresh_autostart_status(&auto_launch) {
                eprintln!("Warning: failed to query autostart status: {warning}");
            }
        }
        Err(warning) => {
            eprintln!("Warning: failed to initialize autostart adapter: {warning}");
        }
    }

    let instance_guard_slot = std::sync::Arc::new(std::sync::Mutex::new(instance_guard));
    let guard_for_quit = std::sync::Arc::clone(&instance_guard_slot);

    let shell_app_slot: std::rc::Rc<std::cell::RefCell<Option<Entity<LoginApp>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let app = application()
        .with_assets(assets::AllAssets)
        .with_http_client(Arc::new(http_bridge::UreqGpuiHttpClient::new()));
    if cfg!(target_os = "macos") {
        let reopen_slot = std::rc::Rc::clone(&shell_app_slot);
        app.on_reopen(move |cx| {
            if let Some(entity) = reopen_slot.borrow().clone() {
                LoginApp::activate_or_reopen_with(entity, cx, |_, _, _| {});
            }
        });
    }
    let shell_app_slot_for_run = std::rc::Rc::clone(&shell_app_slot);
    app.run(move |cx| {
        init(cx);

        let displays = display_rects(cx);
        let saved_bounds = desktop_lifecycle.bounds_info_path().and_then(|path| {
            match window_bounds::load_window_bounds(&path) {
                Ok(bounds) => bounds,
                Err(err) => {
                    eprintln!("Warning: failed to load window bounds: {err}");
                    None
                }
            }
        });
        let resolved = window_bounds::resolve_startup_window(
            saved_bounds,
            &displays,
            desktop_lifecycle.cli_fullscreen(),
            desktop_lifecycle.settings().start_in_fullscreen,
        );
        let initial_rect = if resolved.used_fallback && displays.is_empty() {
            Bounds::centered(
                None,
                size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
                cx,
            )
        } else {
            Bounds::new(
                point(px(resolved.bounds.x as f32), px(resolved.bounds.y as f32)),
                size(
                    px(resolved.bounds.width as f32),
                    px(resolved.bounds.height as f32),
                ),
            )
        };
        let initial_mode = resolved.mode;
        let initial_windowed = window_bounds::SavedWindowBounds {
            x: f32::from(initial_rect.origin.x).round() as i32,
            y: f32::from(initial_rect.origin.y).round() as i32,
            width: f32::from(initial_rect.size.width).round().max(0.0) as u32,
            height: f32::from(initial_rect.size.height).round().max(0.0) as u32,
            maximized: false,
        };
        let tracker = window_bounds::MainWindowBoundsTracker::new(
            initial_windowed,
            initial_mode,
            saved_bounds,
        );
        let hide_on_start = desktop_lifecycle.settings().hide_on_start;
        let app_entity =
            cx.new(|cx| LoginApp::new_headless(cx, desktop_lifecycle, tracker, instance_rx));
        // Keep Entity<LoginApp> strongly owned at the App level so headless runtime state,
        // WebSockets, notifications, IPC, and Popout Windows survive closing the Main Window.
        cx.set_global(HeadlessShellGlobal(app_entity.clone()));
        *shell_app_slot_for_run.borrow_mut() = Some(app_entity.clone());

        let (tray_event_tx, tray_event_rx) = wake_channel::channel::<desktop_shell::TrayEvent>();
        desktop_shell::install_tray_event_handlers(tray_event_tx);
        let shell_port: Arc<dyn desktop_shell::DesktopShellPort> =
            Arc::new(desktop_shell::OsDesktopShellAdapter::new());
        app_entity.update(cx, |app, cx| {
            app.install_desktop_shell(shell_port, Some(tray_event_rx), cx);
        });

        let weak_app = app_entity.downgrade();
        app_menu::register_menu_action_handlers(cx, move |command, cx| {
            dispatch_global_menu_command(weak_app.clone(), command, cx);
        });

        // Register after LoginApp::new_headless so LoginApp's FIFO on_app_quit bounds flush runs
        // before the single-instance lock and socket are released.
        cx.on_app_quit(move |_| {
            let guard = guard_for_quit.lock().ok().and_then(|mut slot| slot.take());
            drop(guard);
            async {}
        })
        .detach();

        let startup_decision = app_entity
            .read(cx)
            .shell_coordinator
            .startup_window_decision(hide_on_start);
        if startup_decision == shell_runtime::StartupWindowDecision::OpenMainWindow {
            LoginApp::open_main_window_for_app(app_entity, cx, None);
        }
    });
    drop(instance_guard_slot);
}

fn find_popout_by_window(
    weak_app: &WeakEntity<LoginApp>,
    handle: AnyWindowHandle,
    cx: &App,
) -> Option<(servers::ViewId, Entity<popout::PopoutWindowApp>)> {
    weak_app
        .read_with(cx, |app, _| {
            app.popout_handles
                .iter()
                .find_map(|(id, (h, entity))| (*h == handle).then(|| (id.clone(), entity.clone())))
        })
        .ok()
        .flatten()
}

fn dispatch_global_menu_command(
    weak_app: WeakEntity<LoginApp>,
    command: app_menu::MenuCommand,
    cx: &mut App,
) {
    use app_menu::MenuRoute;

    let route = app_menu::route_menu_command(command);
    if route == MenuRoute::Ignore {
        return;
    }

    let active_window = cx.active_window();
    let main_window = weak_app
        .read_with(cx, |app, _| app.main_window_handle)
        .ok()
        .flatten();
    let target_window = active_window.or(main_window);

    match route {
        MenuRoute::Ignore => {}
        MenuRoute::HideApp => cx.hide(),
        MenuRoute::HideOthers => {
            if cfg!(target_os = "macos") {
                cx.hide_other_apps();
            }
        }
        MenuRoute::ShowAll => {
            if cfg!(target_os = "macos") {
                cx.unhide_other_apps();
            }
        }
        MenuRoute::BringAllToFront => {
            cx.activate(true);
            for handle in cx.windows() {
                if Some(handle) != main_window {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
            }
            if let Some(handle) = main_window {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        }
        MenuRoute::OpenExternalUrl(url) => cx.open_url(&url),
        MenuRoute::CopyText(text) => {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            let _ = weak_app.update(cx, |app, cx| {
                app.show_toast("Copied to clipboard", false, cx);
            });
        }
        MenuRoute::About => {
            let _ = weak_app.update(cx, |app, cx| {
                app.show_toast(
                    format!("{} {}", app_menu::APP_NAME, app_menu::DESKTOP_APP_VERSION),
                    false,
                    cx,
                );
            });
        }
        MenuRoute::MinimizeWindow => {
            if let Some(handle) = target_window {
                let _ = handle.update(cx, |_, window, _| window.minimize_window());
            }
        }
        MenuRoute::ZoomWindow => {
            if let Some(handle) = target_window {
                let _ = handle.update(cx, |_, window, _| window.zoom_window());
            }
        }
        MenuRoute::ToggleFullScreen => {
            if let Some(handle) = target_window {
                let _ = handle.update(cx, |_, window, _| window.toggle_fullscreen());
            }
        }
        MenuRoute::Zoom(shortcut) => {
            if let Some(handle) = target_window {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = weak_app.update(cx, |app, cx| {
                        app.apply_zoom_shortcut(shortcut, Some(window), handle, cx);
                    });
                });
            }
        }
        MenuRoute::Quit => {
            LoginApp::quit_via_main_or_headless(&weak_app, cx);
        }
        MenuRoute::CloseWindow => {
            if let Some(handle) = active_window
                && Some(handle) != main_window
            {
                let popout = find_popout_by_window(&weak_app, handle, cx);
                if let Some((view_id, popout_entity)) = popout {
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = popout_entity.update(cx, |p, cx| {
                            p.flush_draft_to_main(cx);
                        });
                        let _ = weak_app.update(cx, |app, cx| {
                            app.handle_popout_window_closed(&view_id, cx);
                        });
                        window.remove_window();
                    });
                    return;
                }
            }
            if let Some(handle) = main_window {
                let _ = handle.update(cx, |_, window, cx| {
                    let should_close = weak_app
                        .update(cx, |app, cx| {
                            app.request_main_window_close(Some(window), cx)
                        })
                        .unwrap_or(false);
                    if should_close {
                        window.remove_window();
                    }
                });
            }
        }
        MenuRoute::PopoutCopyLink => {
            if let Some(handle) = active_window
                && Some(handle) != main_window
                && let Some((view_id, _)) = find_popout_by_window(&weak_app, handle, cx)
            {
                let _ = weak_app.update(cx, |app, cx| {
                    app.copy_popout_link(&view_id, cx);
                });
            }
        }
        MenuRoute::PopoutMoveToMainWindow => {
            if let Some(handle) = active_window
                && Some(handle) != main_window
                && let Some((view_id, popout_entity)) = find_popout_by_window(&weak_app, handle, cx)
            {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = popout_entity.update(cx, |p, cx| {
                        p.flush_draft_to_main(cx);
                    });
                    let _ = weak_app.update(cx, |app, cx| {
                        app.dock_popout_to_main(&view_id, cx);
                    });
                    window.remove_window();
                });
            }
        }
        MenuRoute::OpenSettings
        | MenuRoute::ClearCurrentServerData
        | MenuRoute::ClearAllData
        | MenuRoute::Reload
        | MenuRoute::HardReload
        | MenuRoute::ShowServers
        | MenuRoute::SignInToAnotherServer
        | MenuRoute::NewWindow
        | MenuRoute::NewTab
        | MenuRoute::CloseTab
        | MenuRoute::Find
        | MenuRoute::SwitchServer(_)
        | MenuRoute::SwitchTab(_)
        | MenuRoute::SelectNextTab
        | MenuRoute::SelectPreviousTab => {
            let Some(entity) = weak_app.upgrade() else {
                return;
            };
            LoginApp::activate_or_reopen_with(entity, cx, move |app, window, cx| match route {
                MenuRoute::OpenSettings => app.open_desktop_settings(cx),
                MenuRoute::ClearCurrentServerData => app.prompt_clear_active_server_data(cx),
                MenuRoute::ClearAllData => app.prompt_clear_all_data(cx),
                MenuRoute::Reload => app.reload_active_view(cx),
                MenuRoute::HardReload => app.hard_reload_active_view(cx),
                MenuRoute::ShowServers => {
                    app.server_switcher.toggle_with_active(
                        app.server_runtime.active_server_index(),
                        app.server_runtime.len(),
                    );
                    cx.notify();
                }
                MenuRoute::SignInToAnotherServer => app.open_add_server_modal(window, cx),
                MenuRoute::NewWindow => app.pop_out_active_channel(window, cx),
                MenuRoute::NewTab => app.open_new_tab(window, cx),
                MenuRoute::CloseTab => app.close_active_tab(window, cx),
                MenuRoute::Find => app.open_search(Some(window), cx),
                MenuRoute::SwitchServer(server_id) => {
                    app.server_switcher.close();
                    app.switch_to_server(server_id, window, cx);
                }
                MenuRoute::SwitchTab(view_id) => app.switch_to_tab(view_id, window, cx),
                MenuRoute::SelectNextTab => app.cycle_tab(1, window, cx),
                MenuRoute::SelectPreviousTab => app.cycle_tab(-1, window, cx),
                _ => {}
            });
        }
    }
}

fn apply_status_change(
    own_user_id: Option<&str>,
    own_status: &mut Option<String>,
    own_dnd_end_time: &mut Option<i64>,
    statuses: Option<&mut HashMap<String, String>>,
    user_id: String,
    status: String,
) -> bool {
    let mut changed = false;
    if own_user_id == Some(user_id.as_str()) {
        if status != "dnd" && own_dnd_end_time.is_some() {
            *own_dnd_end_time = None;
            changed = true;
        }
        if own_status.as_deref() != Some(status.as_str()) {
            *own_status = Some(status.clone());
            changed = true;
        }
    }
    if let Some(statuses) = statuses
        && statuses.get(&user_id).map(String::as_str) != Some(status.as_str())
    {
        statuses.insert(user_id, status);
        changed = true;
    }
    changed
}

fn apply_preference_sync_events(
    preferences: &mut Vec<Preference>,
    prefs: Vec<Preference>,
    deleted: bool,
    rhs_mode: search::RhsMode,
    rhs_results: &mut Vec<search::SearchResultItem>,
    lookup_cached_post: impl Fn(&str) -> Option<mattermost::Post>,
) -> bool {
    let mut changed = false;
    for pref in prefs {
        if deleted {
            let before_prefs = preferences.len();
            preferences.retain(|p| !(p.category == pref.category && p.name == pref.name));
            if preferences.len() != before_prefs {
                changed = true;
            }
            if pref.is_flagged_post()
                && search::apply_saved_post_to_rhs_list(
                    rhs_mode,
                    rhs_results,
                    None,
                    &pref.name,
                    false,
                    None,
                )
                .is_some()
            {
                changed = true;
            }
        } else {
            if let Some(existing) = preferences
                .iter_mut()
                .find(|p| p.category == pref.category && p.name == pref.name)
            {
                if existing.value != pref.value || existing.user_id != pref.user_id {
                    existing.value = pref.value.clone();
                    existing.user_id = pref.user_id.clone();
                    changed = true;
                }
            } else {
                preferences.push(pref.clone());
                changed = true;
            }

            if pref.is_flagged_post() {
                let is_saved = pref.is_flagged_post_saved();
                let cached_post = if is_saved {
                    lookup_cached_post(&pref.name)
                } else {
                    None
                };
                let before_len = rhs_results.len();
                search::apply_saved_post_to_rhs_list(
                    rhs_mode,
                    rhs_results,
                    cached_post,
                    &pref.name,
                    is_saved,
                    None,
                );
                if rhs_results.len() != before_len {
                    changed = true;
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::{decode_fetched_image, detect_image_format, post_needs_file_hydration};
    use crate::mattermost;
    use gpui_kit::{ImageFormat, assets};

    #[test]
    fn detect_image_format_prefers_magic_bytes_then_mime() {
        assert_eq!(
            detect_image_format(Some("image/png"), b""),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            detect_image_format(Some("image/jpg"), b""),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(
            detect_image_format(None, b"\x89PNG\r\n\x1a\nrest"),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            detect_image_format(Some("image/png"), b"\xff\xd8\xff\xe0jpeg-body"),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(
            detect_image_format(Some("application/octet-stream"), b"\xff\xd8\xff\xe0"),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(
            detect_image_format(None, b"RIFF1234WEBP"),
            Some(ImageFormat::Webp)
        );
        assert_eq!(
            detect_image_format(None, b"II*\x00rest"),
            Some(ImageFormat::Tiff)
        );
        assert_eq!(
            detect_image_format(None, b"\x00\x00\x01\x00rest"),
            Some(ImageFormat::Ico)
        );
        assert_eq!(
            detect_image_format(None, b"<html>not an image</html>"),
            None
        );
    }

    #[test]
    fn decode_fetched_image_decodes_valid_png_and_rejects_corrupt_bytes() {
        // Minimal valid 1x1 RGBA PNG.
        const PNG_1X1: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99,
            0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let renderer = gpui_kit::SvgRenderer::new(std::sync::Arc::new(assets::AllAssets));
        let ok = decode_fetched_image(
            mattermost::FetchedImage {
                bytes: PNG_1X1.to_vec(),
                content_type: Some("image/jpeg".to_string()),
            },
            &renderer,
        );
        assert!(ok.is_some(), "valid 1x1 PNG must decode despite wrong MIME");

        let bad = decode_fetched_image(
            mattermost::FetchedImage {
                bytes: b"\x89PNG\r\n\x1a\ncorrupt".to_vec(),
                content_type: Some("image/png".to_string()),
            },
            &renderer,
        );
        assert!(bad.is_none(), "corrupt PNG must return None for fallback");
    }

    #[test]
    fn post_needs_file_hydration_checks_file_ids_and_metadata_files() {
        let mut post = mattermost::Post::default();
        assert!(!post_needs_file_hydration(&post));

        post.file_ids = vec!["f1".to_string()];
        assert!(post_needs_file_hydration(&post));

        post.metadata = Some(mattermost::PostMetadata {
            files: vec![],
            ..Default::default()
        });
        assert!(post_needs_file_hydration(&post));

        post.metadata = Some(mattermost::PostMetadata {
            files: vec![mattermost::FileInfo {
                id: "f1".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(!post_needs_file_hydration(&post));
    }

    #[test]
    fn apply_status_change_returns_false_for_unchanged_status_and_true_on_change() {
        use std::collections::HashMap;

        let mut own_status = Some("online".to_string());
        let mut own_dnd_end_time = None;
        let mut statuses = HashMap::from([("u1".to_string(), "online".to_string())]);

        // Unchanged status for own user & sidebar map
        assert!(!super::apply_status_change(
            Some("u1"),
            &mut own_status,
            &mut own_dnd_end_time,
            Some(&mut statuses),
            "u1".to_string(),
            "online".to_string(),
        ));

        // Changed status for own user
        assert!(super::apply_status_change(
            Some("u1"),
            &mut own_status,
            &mut own_dnd_end_time,
            Some(&mut statuses),
            "u1".to_string(),
            "away".to_string(),
        ));
        assert_eq!(own_status.as_deref(), Some("away"));
        assert_eq!(statuses.get("u1").map(String::as_str), Some("away"));

        // New user in map
        assert!(super::apply_status_change(
            Some("u1"),
            &mut own_status,
            &mut own_dnd_end_time,
            Some(&mut statuses),
            "u2".to_string(),
            "dnd".to_string(),
        ));
        // Unchanged for u2
        assert!(!super::apply_status_change(
            Some("u1"),
            &mut own_status,
            &mut own_dnd_end_time,
            Some(&mut statuses),
            "u2".to_string(),
            "dnd".to_string(),
        ));
    }

    #[test]
    fn apply_status_change_clears_own_dnd_end_time_when_leaving_dnd() {
        use std::collections::HashMap;

        let mut own_status = Some("dnd".to_string());
        let mut own_dnd_end_time = Some(1_700_000_000);
        let mut statuses = HashMap::from([("u1".to_string(), "dnd".to_string())]);

        assert!(!super::apply_status_change(
            Some("u1"),
            &mut own_status,
            &mut own_dnd_end_time,
            Some(&mut statuses),
            "u1".to_string(),
            "dnd".to_string(),
        ));
        assert_eq!(own_dnd_end_time, Some(1_700_000_000));

        assert!(super::apply_status_change(
            Some("u1"),
            &mut own_status,
            &mut own_dnd_end_time,
            Some(&mut statuses),
            "u1".to_string(),
            "online".to_string(),
        ));
        assert_eq!(own_status.as_deref(), Some("online"));
        assert_eq!(own_dnd_end_time, None);
    }

    #[test]
    fn apply_preference_sync_events_updates_preferences_and_cached_only_saved_messages() {
        use crate::{Preference, mattermost, search};
        use std::collections::HashMap;

        let cached_post = mattermost::Post {
            id: "p-cached".to_string(),
            channel_id: "c1".to_string(),
            message: "cached msg".to_string(),
            ..Default::default()
        };
        let cache = HashMap::from([("p-cached".to_string(), cached_post)]);

        let mut preferences = vec![Preference {
            user_id: "u1".to_string(),
            category: "flagged_post".to_string(),
            name: "p-existing".to_string(),
            value: "true".to_string(),
        }];
        let mut rhs_results = vec![search::SearchResultItem {
            post: mattermost::Post {
                id: "p-existing".to_string(),
                channel_id: "c1".to_string(),
                message: "existing".to_string(),
                ..Default::default()
            },
            matches: Vec::new(),
        }];

        // Remote save of a locally cached post updates preferences AND prepends to Saved Messages
        assert!(super::apply_preference_sync_events(
            &mut preferences,
            vec![Preference {
                user_id: "u1".to_string(),
                category: "flagged_post".to_string(),
                name: "p-cached".to_string(),
                value: "true".to_string(),
            }],
            false,
            search::RhsMode::SavedMessages,
            &mut rhs_results,
            |id| cache.get(id).cloned(),
        ));
        assert!(mattermost::is_post_saved(&preferences, "p-cached"));
        assert_eq!(
            rhs_results
                .iter()
                .map(|i| i.post.id.as_str())
                .collect::<Vec<_>>(),
            vec!["p-cached", "p-existing"]
        );

        // Remote save of an uncached post updates preferences but does NOT insert into Saved Messages
        assert!(super::apply_preference_sync_events(
            &mut preferences,
            vec![Preference {
                user_id: "u1".to_string(),
                category: "flagged_post".to_string(),
                name: "p-uncached".to_string(),
                value: "true".to_string(),
            }],
            false,
            search::RhsMode::SavedMessages,
            &mut rhs_results,
            |id| cache.get(id).cloned(),
        ));
        assert!(mattermost::is_post_saved(&preferences, "p-uncached"));
        assert_eq!(
            rhs_results
                .iter()
                .map(|i| i.post.id.as_str())
                .collect::<Vec<_>>(),
            vec!["p-cached", "p-existing"]
        );

        // Remote preferences_deleted removes preference AND removes from Saved Messages
        assert!(super::apply_preference_sync_events(
            &mut preferences,
            vec![Preference {
                user_id: "u1".to_string(),
                category: "flagged_post".to_string(),
                name: "p-existing".to_string(),
                value: "true".to_string(),
            }],
            true,
            search::RhsMode::SavedMessages,
            &mut rhs_results,
            |id| cache.get(id).cloned(),
        ));
        assert!(!mattermost::is_post_saved(&preferences, "p-existing"));
        assert_eq!(
            rhs_results
                .iter()
                .map(|i| i.post.id.as_str())
                .collect::<Vec<_>>(),
            vec!["p-cached"]
        );

        // Non-flagged preference upsert updates preferences without touching RHS results
        assert!(super::apply_preference_sync_events(
            &mut preferences,
            vec![Preference {
                user_id: "u1".to_string(),
                category: "display_settings".to_string(),
                name: "use_military_time".to_string(),
                value: "true".to_string(),
            }],
            false,
            search::RhsMode::SavedMessages,
            &mut rhs_results,
            |id| cache.get(id).cloned(),
        ));
        assert_eq!(rhs_results.len(), 1);
    }

    #[gpui_kit::test]
    fn clicking_channel_message_opens_thread(cx: &mut gpui_kit::TestAppContext) {
        use super::{
            LoginApp, LoginSuccess, ServerWorkspaceCache, Team, TeamSidebarData, chat, mattermost,
            servers,
        };
        use gpui_kit::{AppContext as _, Entity, SharedString, test::TestWindowExt as _};
        use std::collections::HashMap;

        cx.update(gpui_kit::init);

        let transport = std::sync::Arc::new(
            mattermost::InMemoryTransport::new()
                .on_response(
                    mattermost::HttpMethod::Get,
                    "/api/v4/files/f1/preview",
                    mattermost::HttpResponse {
                        status: 404,
                        headers: Vec::new(),
                        body: Vec::new(),
                    },
                )
                .on_response(
                    mattermost::HttpMethod::Get,
                    "/api/v4/files/f1",
                    mattermost::HttpResponse {
                        status: 404,
                        headers: Vec::new(),
                        body: Vec::new(),
                    },
                )
                .on_json(
                    mattermost::HttpMethod::Post,
                    "/api/v4/users/ids",
                    200,
                    &serde_json::json!([]),
                )
                .on_json(
                    mattermost::HttpMethod::Post,
                    "/api/v4/users/status/ids",
                    200,
                    &serde_json::json!([]),
                )
                .on_json(
                    mattermost::HttpMethod::Get,
                    "/api/v4/posts/p1/thread?perPage=100",
                    200,
                    &serde_json::json!({
                        "order": ["p1"],
                        "posts": {
                            "p1": {
                                "id": "p1",
                                "create_at": 1700000000000_i64,
                                "user_id": "u1",
                                "channel_id": "c1",
                                "message": "Hello [example](https://example.com)",
                                "metadata": {
                                    "files": [{
                                        "id": "f1",
                                        "name": "pic.png",
                                        "extension": "png",
                                        "size": 1024,
                                        "mime_type": "image/png",
                                        "width": 100,
                                        "height": 100,
                                        "has_preview_image": true
                                    }]
                                }
                            }
                        }
                    }),
                ),
        );
        let client = mattermost::MattermostClient::with_transport(transport);
        let runtime = servers::ServerRuntime::empty(
            servers::RuntimeConfig::with_path(None),
            Box::new(servers::InMemoryCredentialStore::default()),
        );

        let mut app_entity: Option<Entity<LoginApp>> = None;
        let window_handle = cx.add_window(|window, cx| {
            let entity = cx.new(|cx| {
                let mut app = LoginApp::new_with_runtime(
                    window,
                    cx,
                    crate::desktop::DesktopLifecycle::empty(None),
                    client,
                    runtime,
                );
                app.is_restoring_session = false;
                let session = LoginSuccess {
                    user: mattermost::MattermostUser {
                        id: "u1".to_string(),
                        username: "alice".to_string(),
                        ..Default::default()
                    },
                    token: Some("tok-1".to_string()),
                    server_url: "https://mm.example.com".to_string(),
                };
                let (server_id, _) = app
                    .server_runtime
                    .add_server(
                        "Example".to_string(),
                        "https://mm.example.com".to_string(),
                        None,
                        None,
                    )
                    .expect("add server");
                app.active_session = app.http_client.session(&session).ok();
                let _ = app
                    .server_runtime
                    .sign_in(Some(&server_id), session.clone());
                app.session = Some(session);

                let team = Team {
                    id: "t1".to_string(),
                    display_name: "Engineering".to_string(),
                    name: "eng".to_string(),
                    description: String::new(),
                    delete_at: 0,
                };
                let channel = mattermost::Channel {
                    id: "c1".to_string(),
                    team_id: "t1".to_string(),
                    channel_type: "O".to_string(),
                    display_name: "Town Square".to_string(),
                    name: "town-square".to_string(),
                    ..Default::default()
                };
                app.teams = vec![team];
                app.active_team_id = Some("t1".to_string());
                app.selected_channel_id = Some("c1".to_string());
                app.sidebar_data = Some(TeamSidebarData {
                    team_id: "t1".to_string(),
                    channels: vec![channel.clone()],
                    members_by_channel: HashMap::new(),
                    categories: mattermost::OrderedSidebarCategories::default(),
                    users_by_id: HashMap::new(),
                    statuses_by_user_id: HashMap::new(),
                    preferences: Vec::new(),
                });

                let mut posts_by_id = HashMap::new();
                posts_by_id.insert(
                    "p1".to_string(),
                    mattermost::Post {
                        id: "p1".to_string(),
                        create_at: 1_700_000_000_000,
                        user_id: "u1".to_string(),
                        channel_id: "c1".to_string(),
                        message: "Hello [example](https://example.com)".to_string(),
                        metadata: Some(mattermost::PostMetadata {
                            files: vec![mattermost::FileInfo {
                                id: "f1".to_string(),
                                name: "pic.png".to_string(),
                                extension: "png".to_string(),
                                size: 1024,
                                mime_type: "image/png".to_string(),
                                width: 100,
                                height: 100,
                                has_preview_image: true,
                            }],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                );
                let mut chat_cache = chat::ChannelChatCache::default();
                chat_cache.posts_by_id = posts_by_id;
                chat_cache.chronological_ids = vec!["p1".to_string()];
                chat_cache.has_loaded_once = true;
                let mut server_cache = ServerWorkspaceCache::default();
                server_cache
                    .channels_by_id
                    .insert("c1".to_string(), channel);
                server_cache
                    .chat_caches
                    .insert("c1".to_string(), chat_cache);
                app.workspace_caches.insert(server_id, server_cache);
                app.rebuild_active_timeline(false, cx);
                app
            });
            app_entity = Some(entity.clone());
            gpui_kit::base::Root::new(entity, window, cx)
        });

        let app_entity = app_entity.expect("app entity created");
        cx.update_window(window_handle.into(), |_, window, cx| {
            use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};

            window.render_frame(cx);
            let target = window
                .within(SharedString::from("chat-scroller-c1"))
                .elements()
                .into_iter()
                .find(|el| {
                    el.path()
                        .iter()
                        .any(|id| format!("{id:?}").contains("chat-post-chat:p1"))
                })
                .expect("post row descendant should be rendered");
            let pos = target.bounds().center();
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: pos,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: pos,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
            window.render_frame(cx);
        })
        .expect("window update succeeded");

        cx.read(|cx| {
            let app = app_entity.read(cx);
            let thread = app
                .active_cache()
                .and_then(|c| c.active_thread.as_ref())
                .expect("clicking channel message should open thread");
            assert_eq!(thread.root_post_id, "p1");
        });
    }

    #[gpui_kit::test]
    fn headless_runtime_survives_main_window_detach_reattach_and_quits_without_window(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::{
            LoginApp, LoginSuccess, composer, desktop, servers, shell_runtime, window_bounds, zoom,
        };
        use gpui_kit::{AnyWindowHandle, AppContext as _};

        cx.update(|cx| {
            gpui_kit::component::init(cx);
        });

        let temp_dir =
            std::env::temp_dir().join(format!("chotamatter-headless-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let data_dir = desktop::DataDir::resolve(Some(&temp_dir)).expect("data dir");
        let cli = desktop::CliArgs::default();
        let (mut lifecycle, _) = desktop::DesktopLifecycle::load_or_default(Some(data_dir), &cli);
        let mut settings = lifecycle.settings().clone();
        settings.zoom_factor = 1.2;
        lifecycle.update_settings(settings);
        let bounds_path = lifecycle.bounds_info_path().expect("bounds path");

        let initial_bounds = window_bounds::SavedWindowBounds {
            x: 120,
            y: 140,
            width: 1180,
            height: 760,
            maximized: false,
        };
        let tracker = window_bounds::MainWindowBoundsTracker::new(
            initial_bounds,
            window_bounds::StartupWindowMode::Windowed,
            None,
        );
        let runtime = servers::ServerRuntime::empty(
            servers::RuntimeConfig::with_path(None),
            Box::new(servers::InMemoryCredentialStore::default()),
        );
        let client = mattermost::MattermostClient::new();

        // 1. Create LoginApp headlessly with zero open windows.
        let app_entity = cx.new(|cx| {
            let mut app =
                LoginApp::new_headless_with_runtime(cx, lifecycle, client, runtime, tracker);
            app.set_tray_active(true, cx);
            let (server_id, _) = app
                .server_runtime
                .add_server(
                    "HQ".to_string(),
                    "https://mm.hq.example.com".to_string(),
                    None,
                    None,
                )
                .expect("add server");
            let session = LoginSuccess {
                user: mattermost::MattermostUser {
                    id: "u1".to_string(),
                    username: "alice".to_string(),
                    ..Default::default()
                },
                token: Some("tok-hq".to_string()),
                server_url: "https://mm.hq.example.com".to_string(),
            };
            let _ = app
                .server_runtime
                .sign_in(Some(&server_id), session.clone());
            app.session = Some(session);
            app.workspace_caches.entry(server_id).or_default();
            app.filter_query = "eng".to_string();
            app.search.query = "from:alice".to_string();
            app.selected_channel_id = Some("c1".to_string());
            app.channel_composer_key = Some("channel:c1".to_string());
            app.composer_drafts.insert(
                "channel:c1".to_string(),
                composer::ComposerDraft {
                    text: "draft survives detach".to_string(),
                    ..Default::default()
                },
            );
            app
        });

        cx.read(|cx| {
            let app = app_entity.read(cx);
            assert!(app.main_window_handle.is_none());
            assert!(app.main_views.is_none());
            assert_eq!(
                app.shell_coordinator.quit_mode(),
                shell_runtime::ShellQuitMode::Explicit
            );
            assert!(app.close_lifecycle.tray_active());
            assert_eq!(app.server_runtime.len(), 1);
        });

        // 2. Attach first Main Window and verify state restoration + zoom rem_size.
        let win1 = cx.add_window(|window, cx| {
            app_entity.update(cx, |app, cx| {
                app.attach_main_window(window, cx);
            });
            gpui_kit::base::Root::new(app_entity.clone(), window, cx)
        });
        cx.update_window(win1.into(), |_, window, cx| {
            let app = app_entity.read(cx);
            assert_eq!(app.main_window_handle, Some(window.window_handle()));
            let views = app.views();
            assert_eq!(
                views.server_input.read(cx).value().as_ref(),
                "https://mm.hq.example.com"
            );
            assert_eq!(views.filter_input.read(cx).value().as_ref(), "eng");
            assert_eq!(views.search_input.read(cx).value().as_ref(), "from:alice");
            assert_eq!(
                views.channel_composer.input.read(cx).value().as_ref(),
                "draft survives detach"
            );
            assert!((f32::from(window.rem_size()) - zoom::rem_size_px_for(1.2)).abs() < 0.01);
        })
        .expect("inspect win1");

        // 3. Detach first Main Window under QuitMode::Explicit and verify headless survival.
        let win1_id = AnyWindowHandle::from(win1).window_id();
        app_entity.update(cx, |app, cx| {
            app.detach_main_window(win1_id, cx);
            let mut next = app.desktop.settings().clone();
            next.zoom_factor = 1.4;
            app.desktop.update_settings(next);
        });

        cx.read(|cx| {
            let app = app_entity.read(cx);
            assert!(app.main_window_handle.is_none());
            assert!(app.main_views.is_none());
            assert!(!app.shell_coordinator.is_main_window_attached());
            assert!(!app.shell_coordinator.will_app_quit());
            assert_eq!(app.server_runtime.len(), 1);
            assert!(app.session.is_some());
            assert_eq!(app.workspace_caches.len(), 1);
            assert_eq!(app.filter_query, "eng");
            assert_eq!(app.search.query, "from:alice");
            assert_eq!(
                app.composer_drafts
                    .get("channel:c1")
                    .map(|d| d.text.as_str()),
                Some("draft survives detach")
            );
        });

        // 4. Re-attach a second Main Window and confirm live state + updated zoom are restored.
        let win2 = cx.add_window(|window, cx| {
            app_entity.update(cx, |app, cx| {
                app.attach_main_window(window, cx);
            });
            gpui_kit::base::Root::new(app_entity.clone(), window, cx)
        });
        cx.update_window(win2.into(), |_, window, cx| {
            let app = app_entity.read(cx);
            assert_eq!(app.main_window_handle, Some(window.window_handle()));
            let views = app.views();
            assert_eq!(
                views.server_input.read(cx).value().as_ref(),
                "https://mm.hq.example.com"
            );
            assert_eq!(views.filter_input.read(cx).value().as_ref(), "eng");
            assert_eq!(views.search_input.read(cx).value().as_ref(), "from:alice");
            assert_eq!(
                views.channel_composer.input.read(cx).value().as_ref(),
                "draft survives detach"
            );
            assert!((f32::from(window.rem_size()) - zoom::rem_size_px_for(1.4)).abs() < 0.01);
        })
        .expect("inspect win2");

        // 5. Detach again, flip tray off -> QuitMode returns to Default, then explicit quit works
        // cleanly with zero Main Windows open and flushes bounds-info.json to disk.
        let win2_id = AnyWindowHandle::from(win2).window_id();
        app_entity.update(cx, |app, cx| {
            app.detach_main_window(win2_id, cx);
            app.set_tray_active(false, cx);
            assert_eq!(
                app.shell_coordinator.quit_mode(),
                shell_runtime::ShellQuitMode::Default
            );
            assert!(!app.close_lifecycle.tray_active());
            app.quit_immediately(None, cx);
        });

        cx.read(|cx| {
            let app = app_entity.read(cx);
            assert!(app.shell_coordinator.will_app_quit());
            assert!(app.close_lifecycle.will_app_quit());
            assert!(app.popout_handles.is_empty());
        });
        let saved = window_bounds::load_window_bounds(&bounds_path)
            .expect("read bounds")
            .expect("bounds flushed on explicit quit without main window");
        assert_eq!(saved, initial_bounds);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[gpui_kit::test]
    fn tray_shell_wiring_handles_hide_on_start_live_toggle_guards_hide_restore_and_quit(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::Arc;

        use crate::{
            LoginApp, close_lifecycle, desktop, desktop_shell, mattermost, popout, servers,
            shell_runtime, wake_channel, window_bounds,
        };
        use gpui_kit::{AnyWindowHandle, AppContext as _};

        cx.update(|cx| {
            gpui_kit::component::init(cx);
        });

        let temp_dir = std::env::temp_dir().join(format!(
            "chotamatter-tray-wiring-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let data_dir = desktop::DataDir::resolve(Some(&temp_dir)).expect("data dir");
        let cli = desktop::CliArgs::default();
        let (mut lifecycle, _) = desktop::DesktopLifecycle::load_or_default(Some(data_dir), &cli);
        let bounds_path = lifecycle.bounds_info_path().expect("bounds path");
        let initial_bounds = window_bounds::SavedWindowBounds {
            x: 100,
            y: 120,
            width: 1100,
            height: 760,
            maximized: false,
        };

        let mut settings = lifecycle.settings().clone();
        settings.hide_on_start = true;
        settings.minimize_to_tray = true;
        settings.always_minimize = true;
        settings.always_close = false;
        settings.show_tray_icon = true;
        lifecycle.update_settings(settings);

        let tracker = window_bounds::MainWindowBoundsTracker::new(
            initial_bounds,
            window_bounds::StartupWindowMode::Windowed,
            Some(initial_bounds),
        );
        let runtime = servers::ServerRuntime::empty(
            servers::RuntimeConfig::with_path(None),
            Box::new(servers::InMemoryCredentialStore::default()),
        );
        let client = mattermost::MattermostClient::new();

        // 1. Without an available tray host (e.g. Linux without StatusNotifierWatcher),
        // `hide_on_start` MUST open the Main Window instead of stranding the app headless.
        let port = desktop_shell::RecordingDesktopShellPort::new(false, false);
        let port_arc: Arc<dyn desktop_shell::DesktopShellPort> = Arc::new(port.clone());
        let (_tray_tx, tray_rx) = wake_channel::channel::<desktop_shell::TrayEvent>();

        let app_entity = cx.new(|cx| {
            let mut app =
                LoginApp::new_headless_with_runtime(cx, lifecycle, client, runtime, tracker);
            let active = app.install_desktop_shell(port_arc.clone(), Some(tray_rx), cx);
            assert!(!active);
            assert_eq!(
                app.shell_coordinator.startup_window_decision(true),
                shell_runtime::StartupWindowDecision::OpenMainWindow
            );
            assert!(!app.close_lifecycle.tray_active());
            assert!(!app.desktop_settings_modal.tray_active);
            assert_eq!(
                app.shell_coordinator.quit_mode(),
                shell_runtime::ShellQuitMode::Default
            );
            app
        });

        // 2. When a tray host IS available, sync flips tray_active = true, QuitMode = Explicit,
        // and hide_on_start chooses StartHeadless.
        port.set_tray_host_available(true);
        app_entity.update(cx, |app, cx| {
            assert!(app.sync_desktop_shell(cx));
            assert!(app.close_lifecycle.tray_active());
            assert!(app.desktop_settings_modal.tray_active);
            assert_eq!(
                app.shell_coordinator.quit_mode(),
                shell_runtime::ShellQuitMode::Explicit
            );
            assert_eq!(
                app.shell_coordinator.startup_window_decision(true),
                shell_runtime::StartupWindowDecision::StartHeadless
            );
        });

        // 3. Toggling show_tray_icon off on non-Windows destroys tray & flips QuitMode live.
        if !cfg!(target_os = "windows") {
            app_entity.update(cx, |app, cx| {
                assert!(!app.set_desktop_show_tray_icon(false, cx));
                assert!(!app.close_lifecycle.tray_active());
                assert!(!app.desktop_settings_modal.tray_active);
                assert_eq!(
                    app.shell_coordinator.quit_mode(),
                    shell_runtime::ShellQuitMode::Default
                );
                assert!(!port.last_tray_request().expect("hide request").visible);

                assert!(app.set_desktop_show_tray_icon(true, cx));
                assert!(app.close_lifecycle.tray_active());
                assert!(app.desktop_settings_modal.tray_active);
                assert_eq!(
                    app.shell_coordinator.quit_mode(),
                    shell_runtime::ShellQuitMode::Explicit
                );
                assert!(port.last_tray_request().expect("show request").visible);
            });
        }

        // 4. Add two servers and verify tray menu refreshes with ordered entries.
        let (s1, s2) = app_entity.update(cx, |app, cx| {
            let (s1, _) = app
                .server_runtime
                .add_server(
                    "Alpha".to_string(),
                    "https://alpha.example.com".to_string(),
                    None,
                    None,
                )
                .expect("add alpha");
            let (s2, _) = app
                .server_runtime
                .add_server(
                    "Beta".to_string(),
                    "https://beta.example.com".to_string(),
                    None,
                    None,
                )
                .expect("add beta");
            let _ = app.server_runtime.switch_to(&s1, None);
            app.refresh_tray_menu(cx);
            app.refresh_shell_badges(cx);
            (s1, s2)
        });
        let menu_req = port.last_tray_request().expect("menu tray req");
        assert_eq!(
            menu_req.menu[0],
            desktop_shell::TrayMenuItemSpec::Server {
                id: s1.0.clone(),
                label: "Alpha".to_string(),
            }
        );
        assert_eq!(
            menu_req.menu[1],
            desktop_shell::TrayMenuItemSpec::Server {
                id: s2.0.clone(),
                label: "Beta".to_string(),
            }
        );

        // 5. Attach Main Window, open a close-confirmation dialog, and verify BOTH
        // OpenSettings and SwitchServer tray events are ignored.
        let win = cx.add_window(|window, cx| {
            app_entity.update(cx, |app, cx| {
                app.attach_main_window(window, cx);
            });
            gpui_kit::base::Root::new(app_entity.clone(), window, cx)
        });

        app_entity.update(cx, |app, cx| {
            let mut next = app.desktop.settings().clone();
            next.minimize_to_tray = false;
            next.always_close = false;
            app.desktop.update_settings(next);
            let action = app.close_lifecycle.request_close(
                close_lifecycle::ClosePlatform::Linux,
                app.desktop.settings(),
            );
            assert_eq!(
                action,
                Some(close_lifecycle::CloseAction::ShowCloseConfirmDialog)
            );
            assert!(app.close_lifecycle.dialog().is_some());
            cx.notify();
        });

        cx.update(|cx| {
            LoginApp::dispatch_tray_event(
                app_entity.clone(),
                desktop_shell::TrayEvent::OpenSettings,
                cx,
            );
            LoginApp::dispatch_tray_event(
                app_entity.clone(),
                desktop_shell::TrayEvent::SwitchServer(s2.clone()),
                cx,
            );
        });
        cx.read(|cx| {
            let app = app_entity.read(cx);
            assert!(
                !app.desktop_settings_modal.is_open,
                "OpenSettings tray click must be ignored while close dialog is open"
            );
            assert_eq!(
                app.server_runtime.active_server_id(),
                Some(s1.clone()),
                "SwitchServer tray click must be ignored while close dialog is open"
            );
        });

        // 6. Dismiss close dialog, verify OpenSettings and SwitchServer work normally.
        app_entity.update(cx, |app, cx| {
            app.cancel_close_dialog(cx);
            let mut next = app.desktop.settings().clone();
            next.minimize_to_tray = true;
            next.always_minimize = true;
            app.desktop.update_settings(next);
        });
        cx.update(|cx| {
            LoginApp::dispatch_tray_event(
                app_entity.clone(),
                desktop_shell::TrayEvent::OpenSettings,
                cx,
            );
            LoginApp::dispatch_tray_event(
                app_entity.clone(),
                desktop_shell::TrayEvent::SwitchServer(s2.clone()),
                cx,
            );
        });
        cx.read(|cx| {
            let app = app_entity.read(cx);
            assert!(app.desktop_settings_modal.is_open);
            assert_eq!(app.server_runtime.active_server_id(), Some(s2));
        });

        // 7. Open a real Popout Window, hide Main Window to tray on Linux, and verify the
        // Popout Window stays open & tracked while Main Window detaches.
        let popout_view_id = servers::ViewId("popout-live-1".to_string());
        let main_for_popout = app_entity.clone();
        let vid_for_popout = popout_view_id.clone();
        let sid_for_popout = s1.clone();
        let mut popout_entity_slot = None;
        let popout_win = cx.add_window(|window, cx| {
            let entity = cx.new(|cx| {
                popout::PopoutWindowApp::new(
                    main_for_popout,
                    vid_for_popout,
                    sid_for_popout,
                    servers::PopoutTarget::Channel {
                        team_id: Some("t1".to_string()),
                        channel_id: "c1".to_string(),
                    },
                    "General".to_string(),
                    window,
                    cx,
                )
            });
            popout_entity_slot = Some(entity.clone());
            gpui_kit::base::Root::new(entity, window, cx)
        });
        let popout_handle: AnyWindowHandle = popout_win.into();
        let popout_entity = popout_entity_slot.expect("popout entity created");
        app_entity.update(cx, |app, _| {
            app.popout_handles
                .insert(popout_view_id.clone(), (popout_handle, popout_entity));
        });

        let win_id = AnyWindowHandle::from(win).window_id();
        let expected_bounds = cx
            .update_window(win.into(), |_, window, cx| {
                let snap = crate::snapshot_window_bounds(window);
                let should_close = app_entity.update(cx, |app, cx| {
                    app.request_main_window_close(Some(window), cx)
                });
                if cfg!(target_os = "linux") {
                    assert!(
                        should_close,
                        "Linux HideToTray must allow closing Main Window"
                    );
                } else {
                    assert!(!should_close);
                }
                window_bounds::SavedWindowBounds {
                    x: snap.x,
                    y: snap.y,
                    width: snap.width,
                    height: snap.height,
                    maximized: snap.is_maximized,
                }
            })
            .expect("request hide to tray");

        if cfg!(target_os = "linux") {
            app_entity.update(cx, |app, cx| {
                app.detach_main_window(win_id, cx);
            });
            cx.read(|cx| {
                let app = app_entity.read(cx);
                assert!(app.main_window_handle.is_none());
                assert!(!app.shell_coordinator.will_app_quit());
                assert_eq!(
                    app.shell_coordinator.on_activate_requested(),
                    shell_runtime::ActivateMainWindowAction::RecreateAndAttach
                );
                assert!(
                    app.popout_handles.contains_key(&popout_view_id),
                    "open Popout Window must stay live when Main Window hides to tray"
                );
            });
        }

        // 8. Explicit Quit from tray closes all Popout Windows, flushes bounds, and shuts down tray port.
        cx.update(|cx| {
            LoginApp::dispatch_tray_event(app_entity.clone(), desktop_shell::TrayEvent::Quit, cx);
        });
        app_entity.update(cx, |app, _| {
            app.teardown_desktop_shell();
        });
        cx.read(|cx| {
            let app = app_entity.read(cx);
            assert!(app.shell_coordinator.will_app_quit());
            assert!(app.close_lifecycle.will_app_quit());
            assert!(
                app.popout_handles.is_empty(),
                "explicit Quit from tray must close all open Popout Windows"
            );
        });
        assert_eq!(port.shutdown_calls(), 1);
        let saved = window_bounds::load_window_bounds(&bounds_path)
            .expect("read bounds")
            .expect("bounds flushed on tray quit");
        assert_eq!(saved, expected_bounds);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[gpui_kit::test]
    fn desktop_tray_and_badge_settings_update_shell_live_and_rollback_without_stale_sync(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::Arc;

        use crate::{
            LoginApp, close_lifecycle, desktop, desktop_shell, mattermost, servers, tray_icons,
            window_bounds,
        };
        use gpui_kit::AppContext as _;

        let temp_dir = std::env::temp_dir().join(format!(
            "chotamatter-settings-live-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let data_dir = desktop::DataDir::from_custom(&temp_dir);
        let (lifecycle, err) = desktop::DesktopLifecycle::load_or_default(
            Some(data_dir.clone()),
            &desktop::CliArgs::default(),
        );
        assert_eq!(err, None);

        let initial_bounds = window_bounds::SavedWindowBounds {
            x: 100,
            y: 120,
            width: 1100,
            height: 760,
            maximized: false,
        };
        let tracker = window_bounds::MainWindowBoundsTracker::new(
            initial_bounds,
            window_bounds::StartupWindowMode::Windowed,
            Some(initial_bounds),
        );
        let runtime = servers::ServerRuntime::empty(
            servers::RuntimeConfig::with_path(None),
            Box::new(servers::InMemoryCredentialStore::default()),
        );
        let client = mattermost::MattermostClient::new();

        let port = desktop_shell::RecordingDesktopShellPort::new(true, false);
        let port_arc: Arc<dyn desktop_shell::DesktopShellPort> = Arc::new(port.clone());

        let app_entity = cx.new(|cx| {
            let mut app =
                LoginApp::new_headless_with_runtime(cx, lifecycle, client, runtime, tracker);
            assert!(app.install_desktop_shell(port_arc.clone(), None, cx));
            app
        });

        // 1. Live success path on Linux: show_tray_icon & tray_icon_theme immediately refresh shell.
        app_entity.update(cx, |app, cx| {
            app.desktop_settings_modal.open_with_platform(
                &mut app.desktop,
                None,
                1,
                true,
                false,
                close_lifecycle::ClosePlatform::Linux,
            );
            assert!(app.set_desktop_tray_icon_theme(desktop::TrayIconTheme::Light, cx));
            assert_eq!(
                app.desktop.settings().tray_icon_theme,
                desktop::TrayIconTheme::Light
            );
            assert_eq!(
                port.last_tray_request().expect("theme req").variant,
                tray_icons::TrayIconVariant::Light
            );

            assert!(!app.set_desktop_show_tray_icon(false, cx));
            assert!(!app.desktop.settings().show_tray_icon);
            assert!(!app.desktop_settings_modal.tray_active);
            assert!(!app.desktop_settings_modal.tray_icon_theme_enabled());
            assert!(!port.last_tray_request().expect("hide req").visible);

            assert!(app.set_desktop_show_tray_icon(true, cx));
            assert!(app.desktop.settings().show_tray_icon);
            assert!(app.desktop_settings_modal.tray_active);
            assert!(app.desktop_settings_modal.tray_icon_theme_enabled());
            assert!(port.last_tray_request().expect("show req").visible);
        });

        // 2. Live success path on Windows: show_unread_badge immediately updates shell coordinator.
        app_entity.update(cx, |app, cx| {
            app.desktop_settings_modal.open_with_platform(
                &mut app.desktop,
                None,
                1,
                true,
                false,
                close_lifecycle::ClosePlatform::Windows,
            );
            let badge_calls_before = port.badge_payloads().len();
            app.set_desktop_show_unread_badge(false, cx);
            assert!(!app.desktop.settings().show_unread_badge);
            assert!(!app.desktop_shell_coordinator.show_unread_badge());
            assert!(port.badge_payloads().len() > badge_calls_before);
        });

        // 3. Save failure rollback: replace config.json with a directory so saves fail.
        // Neither DesktopSettings nor DesktopShellCoordinator / RecordingDesktopShellPort may mutate.
        let _ = std::fs::remove_file(data_dir.config_path());
        std::fs::create_dir_all(data_dir.config_path()).expect("create blocking config dir");

        app_entity.update(cx, |app, cx| {
            app.desktop_settings_modal.open_with_platform(
                &mut app.desktop,
                None,
                1,
                true,
                false,
                close_lifecycle::ClosePlatform::Linux,
            );
            let tray_calls_before = port.tray_requests().len();
            let badge_calls_before = port.badge_payloads().len();

            // show_tray_icon failure must keep tray active and not emit a tray hide request.
            assert!(app.set_desktop_show_tray_icon(false, cx));
            assert!(app.desktop.settings().show_tray_icon);
            assert!(app.desktop_settings_modal.settings_error.is_some());
            assert!(app.desktop_settings_modal.tray_active);
            assert_eq!(port.tray_requests().len(), tray_calls_before);

            // tray_icon_theme failure must keep Light and not emit a tray request.
            app.desktop_settings_modal.settings_error = None;
            assert!(app.set_desktop_tray_icon_theme(desktop::TrayIconTheme::Dark, cx));
            assert_eq!(
                app.desktop.settings().tray_icon_theme,
                desktop::TrayIconTheme::Light
            );
            assert!(app.desktop_settings_modal.settings_error.is_some());
            assert_eq!(port.tray_requests().len(), tray_calls_before);

            // show_unread_badge failure must keep false and not emit a badge update.
            app.desktop_settings_modal.open_with_platform(
                &mut app.desktop,
                None,
                1,
                true,
                false,
                close_lifecycle::ClosePlatform::Windows,
            );
            app.set_desktop_show_unread_badge(true, cx);
            assert!(!app.desktop.settings().show_unread_badge);
            assert!(!app.desktop_shell_coordinator.show_unread_badge());
            assert!(app.desktop_settings_modal.settings_error.is_some());
            assert_eq!(port.badge_payloads().len(), badge_calls_before);
        });

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[gpui_kit::test]
    fn review_fixes_tray_fallback_appearance_change_and_global_menu_restore(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::Arc;

        use crate::{
            LoginApp, app_menu, desktop, desktop_shell, dispatch_global_menu_command, mattermost,
            servers, tray_icons, window_bounds,
        };
        use gpui_kit::AppContext as _;

        cx.update(|cx| {
            gpui_kit::component::init(cx);
        });
        let initial_bounds = window_bounds::SavedWindowBounds {
            x: 100,
            y: 120,
            width: 1100,
            height: 760,
            maximized: false,
        };
        let tracker = window_bounds::MainWindowBoundsTracker::new(
            initial_bounds,
            window_bounds::StartupWindowMode::Windowed,
            Some(initial_bounds),
        );
        let runtime = servers::ServerRuntime::empty(
            servers::RuntimeConfig::with_path(None),
            Box::new(servers::InMemoryCredentialStore::default()),
        );
        let client = mattermost::MattermostClient::new();
        let (lifecycle, err) =
            desktop::DesktopLifecycle::load_or_default(None, &desktop::CliArgs::default());
        assert_eq!(err, None);

        let port = desktop_shell::RecordingDesktopShellPort::new(true, false);
        let port_arc: Arc<dyn desktop_shell::DesktopShellPort> = Arc::new(port.clone());

        let app_entity = cx.new(|cx| {
            let mut app =
                LoginApp::new_headless_with_runtime(cx, lifecycle, client, runtime, tracker);
            assert!(app.install_desktop_shell(port_arc.clone(), None, cx));
            app
        });

        // 1. Empty-server tray menu omits leading separator; blank server name falls back to URL.
        app_entity.read_with(cx, |app, _| {
            let empty_menu = app.build_tray_menu_spec();
            assert!(
                !matches!(
                    empty_menu.first(),
                    Some(desktop_shell::TrayMenuItemSpec::Separator)
                ),
                "empty tray menu must not start with a separator"
            );
        });
        let blank_cfg_dir = std::env::temp_dir().join(format!(
            "chotamatter-review-fix-blank-name-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&blank_cfg_dir);
        std::fs::create_dir_all(&blank_cfg_dir).expect("create blank cfg dir");
        let blank_cfg_path = blank_cfg_dir.join("config.json");
        let blank_servers = [servers::ServerConfigEntry {
            id: "srv-blank".to_string(),
            name: "   ".to_string(),
            url: "https://fallback.example.com".to_string(),
            order: 0,
        }];
        servers::save_config(&blank_cfg_path, &blank_servers, 0, 15).expect("save blank config");
        let (blank_rt, _) = servers::ServerRuntime::open(
            servers::RuntimeConfig::with_path(Some(blank_cfg_path)),
            Box::new(servers::InMemoryCredentialStore::default()),
        )
        .expect("open blank runtime");
        app_entity.update(cx, |app, cx| {
            app.server_runtime = blank_rt;
            app.refresh_tray_menu(cx);
        });
        app_entity.read_with(cx, |app, _| {
            assert_eq!(
                app.build_tray_menu_spec()[0],
                desktop_shell::TrayMenuItemSpec::Server {
                    id: "srv-blank".to_string(),
                    label: "https://fallback.example.com".to_string(),
                }
            );
        });
        let _ = std::fs::remove_dir_all(&blank_cfg_dir);

        // 2. handle_system_appearance_changed reads port.is_system_dark_mode() and updates variant.
        if !cfg!(target_os = "macos") {
            port.set_system_dark(true);
            app_entity.update(cx, |app, cx| {
                app.handle_system_appearance_changed(cx);
            });
            assert_eq!(
                port.last_tray_request().expect("dark theme req").variant,
                tray_icons::TrayIconVariant::Light
            );

            port.set_system_dark(false);
            app_entity.update(cx, |app, cx| {
                app.handle_system_appearance_changed(cx);
            });
            assert_eq!(
                port.last_tray_request().expect("light theme req").variant,
                tray_icons::TrayIconVariant::Dark
            );
        } else {
            port.set_system_dark(true);
            app_entity.update(cx, |app, cx| {
                app.handle_system_appearance_changed(cx);
            });
            assert_eq!(
                port.last_tray_request()
                    .expect("macos template req")
                    .variant,
                tray_icons::TrayIconVariant::Template
            );
        }

        // 3. Global menu commands restore/recreate the detached Main Window.
        let restore_commands = [
            app_menu::MenuCommand::OpenSettings,
            app_menu::MenuCommand::ShowServers,
            app_menu::MenuCommand::ClearCurrentServerData,
            app_menu::MenuCommand::ClearAllData,
            app_menu::MenuCommand::Reload,
            app_menu::MenuCommand::HardReload,
        ];
        for command in restore_commands {
            app_entity.read_with(cx, |app, _| {
                assert!(
                    app.main_window_handle.is_none(),
                    "expected detached Main Window before dispatching {command:?}"
                );
            });
            let weak = app_entity.downgrade();
            cx.update(|cx| {
                dispatch_global_menu_command(weak, command.clone(), cx);
            });
            cx.run_until_parked();
            let recreated_handle = app_entity.read_with(cx, |app, _| {
                app.main_window_handle
                    .unwrap_or_else(|| panic!("{command:?} must restore/recreate Main Window"))
            });
            let _ = cx.update_window(recreated_handle, |_, window, _| {
                window.remove_window();
            });
            app_entity.update(cx, |app, cx| {
                app.detach_main_window(recreated_handle.window_id(), cx);
            });
            cx.run_until_parked();
        }
    }
}
