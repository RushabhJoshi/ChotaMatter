use std::collections::HashMap;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT, TitleBar,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    label::Label,
    native_menu::NativeMenu,
    scroll::ScrollableElement as _,
    text::TextView,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::LoginApp;
use crate::app_menu;
use crate::chat::{
    ActiveThreadState, append_realtime_post_to_thread, apply_post_deleted_to_thread,
    apply_post_edited_to_thread, format_post_time, resolve_post_author,
};
use crate::composer::ComposerDraft;
use crate::icons::{WindowControlSide, icon, icon_px, render_avatar_image, render_window_controls};
use crate::links;
use crate::mattermost::{
    ChannelPostsQuery, CreatePostRequest, Post, PostSearchRequest, Preference,
};
use crate::search::{
    RhsMode, SearchResultItem, apply_posted_to_rhs_list, build_recent_mentions_query,
    time_zone_offset_seconds,
};
use crate::servers::{PopoutTarget, ServerId, ViewId};
use crate::shortcuts::{
    KeyAction, KeyDispatchContext, KeyInput, PopoutWindowKeyContext, resolve_key,
};
use crate::websocket::WebSocketEvent;
use crate::zoom::{self, rem};

const POPOUT_RHS_WIDTH: f32 = 360.0;

/// Root view for a native secondary **Popout Window** hosting a **Channel/DM**, **Thread**, or
/// **Right-Hand Sidebar** view (**Recent Mentions**, **Saved Messages**, Search Results).
/// Observes `main_app` so live WebSocket updates and shared `(server_id, key)` drafts
/// stay synchronized across main-window **Server** switches (`ADR-0004`).
pub(crate) struct PopoutWindowApp {
    main_app: Entity<LoginApp>,
    view_id: ViewId,
    server_id: ServerId,
    target: PopoutTarget,
    title: String,
    menu_open: bool,
    app_menu_ui: app_menu::AppMenuUiState,
    scroller: ScrollHandle,
    rhs_scroller: ScrollHandle,
    // Channel popout state
    channel_posts: Vec<Post>,
    channel_loading: bool,
    channel_error: Option<SharedString>,
    channel_input: Option<Entity<InputState>>,
    channel_sending: bool,
    channel_send_error: Option<SharedString>,
    // Inline RHS state (for Channel popouts)
    inline_rhs_mode: RhsMode,
    inline_search_input: Option<Entity<InputState>>,
    inline_search_query: String,
    // Thread / RHS list state (shared by standalone Thread/RHS popouts and Channel inline RHS)
    thread_state: Option<ActiveThreadState>,
    thread_input: Option<Entity<InputState>>,
    thread_sending: bool,
    thread_error: Option<SharedString>,
    rhs_results: Vec<SearchResultItem>,
    rhs_loading: bool,
    rhs_error: Option<SharedString>,
    // Bottom-left external URL preview overlay (reusing `src/links.rs`)
    url_preview: links::UrlPreviewState,
    url_hover_bridge: links::UrlHoverBridge,
    _subscriptions: Vec<Subscription>,
}

impl PopoutWindowApp {
    pub(crate) fn new(
        main_app: Entity<LoginApp>,
        view_id: ViewId,
        server_id: ServerId,
        target: PopoutTarget,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        window.set_window_title(&title);
        let initial_rem_size = main_app.read(cx).desktop.rem_size_px();
        window.set_rem_size(px(initial_rem_size));

        let mut subscriptions = vec![cx.observe(&main_app, |_, _, cx| cx.notify())];

        // Focus-to-read marking & URL preview blur clear via window activation.
        let main_for_focus = main_app.clone();
        let vid_for_focus = view_id.clone();
        subscriptions.push(
            cx.observe_window_activation(window, move |this, window, cx| {
                if window.is_window_active() {
                    let vid = vid_for_focus.clone();
                    let _ = main_for_focus.update(cx, |app, cx| {
                        app.handle_popout_focused(&vid, cx);
                    });
                } else {
                    this.app_menu_ui.reset_alt_tracker();
                    this.clear_url_preview(cx);
                }
            }),
        );

        // Notify ServerRuntime on close so ADR-0004 visibility refs release cleanly.
        let main_for_close = main_app.clone();
        let vid_for_close = view_id.clone();
        let self_weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = self_weak.update(cx, |this, cx| {
                this.flush_draft_to_main(cx);
            });
            let vid = vid_for_close.clone();
            let _ = main_for_close.update(cx, |app, cx| {
                app.handle_popout_window_closed(&vid, cx);
            });
            true
        });

        // Seed initial state from main_app's retained ADR-0004 cache.
        let (
            initial_channel_posts,
            initial_channel_draft,
            initial_thread,
            initial_draft,
            initial_rhs,
        ) = {
            let app = main_app.read(cx);
            let ch_posts = match &target {
                PopoutTarget::Channel { channel_id, .. } => app
                    .workspace_caches
                    .get(&server_id)
                    .and_then(|c| c.chat_caches.get(channel_id))
                    .map(|cc| {
                        cc.chronological_ids
                            .iter()
                            .filter_map(|id| cc.posts_by_id.get(id).cloned())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let ch_draft = match &target {
                PopoutTarget::Channel { channel_id, .. } => {
                    let key = format!("channel:{channel_id}");
                    app.server_runtime.draft(&server_id, &key).cloned()
                }
                _ => None,
            };
            let thread = match &target {
                PopoutTarget::Thread {
                    channel_id,
                    root_post_id,
                    ..
                } => {
                    if let Some(cache) = app.workspace_caches.get(&server_id) {
                        if let Some(t) = cache.active_thread.as_ref()
                            && t.root_post_id == *root_post_id
                        {
                            Some(t.clone())
                        } else {
                            let mut posts = HashMap::new();
                            let mut order = Vec::new();
                            if let Some(ch_cache) = cache.chat_caches.get(channel_id)
                                && let Some(root) = ch_cache.posts_by_id.get(root_post_id)
                            {
                                posts.insert(root.id.clone(), root.clone());
                                order.push(root.id.clone());
                            }
                            Some(ActiveThreadState {
                                channel_id: channel_id.clone(),
                                root_post_id: root_post_id.clone(),
                                posts_by_id: posts,
                                chronological_ids: order,
                                is_loading: true,
                                error: None,
                            })
                        }
                    } else {
                        Some(ActiveThreadState {
                            channel_id: channel_id.clone(),
                            root_post_id: root_post_id.clone(),
                            posts_by_id: HashMap::new(),
                            chronological_ids: Vec::new(),
                            is_loading: true,
                            error: None,
                        })
                    }
                }
                _ => None,
            };

            let draft = match &target {
                PopoutTarget::Thread { root_post_id, .. } => {
                    let key = format!("thread:{root_post_id}");
                    app.server_runtime.draft(&server_id, &key).cloned()
                }
                _ => None,
            };

            let rhs = match &target {
                PopoutTarget::Thread { .. } => Vec::new(),
                PopoutTarget::RecentMentions { .. }
                    if app.server_runtime.active_server_id().as_ref() == Some(&server_id)
                        && app.search.mode == RhsMode::RecentMentions =>
                {
                    app.search.results.clone()
                }
                PopoutTarget::SavedMessages { .. }
                    if app.server_runtime.active_server_id().as_ref() == Some(&server_id)
                        && app.search.mode == RhsMode::SavedMessages =>
                {
                    app.search.results.clone()
                }
                PopoutTarget::Search { query, .. }
                    if app.server_runtime.active_server_id().as_ref() == Some(&server_id)
                        && app.search.mode == RhsMode::SearchResults
                        && app.search.last_submitted_query.as_deref() == Some(query.as_str()) =>
                {
                    app.search.results.clone()
                }
                _ => Vec::new(),
            };

            (ch_posts, ch_draft, thread, draft, rhs)
        };

        let (channel_input, inline_search_input) = if let PopoutTarget::Channel {
            channel_id, ..
        } = &target
        {
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder("Write a message...");
                if let Some(d) = initial_channel_draft {
                    state.set_value(d.text, window, cx);
                }
                state
            });
            let main_for_draft = main_app.clone();
            let sid = server_id.clone();
            let draft_key = format!("channel:{channel_id}");
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, state, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let text = state.read(cx).value().to_string();
                        let draft = ComposerDraft {
                            text,
                            ..Default::default()
                        };
                        let _ = main_for_draft.update(cx, |app, cx| {
                            app.save_shared_draft(&sid, draft_key.clone(), draft, cx);
                        });
                    }
                    InputEvent::PressEnter { secondary, .. } => {
                        let mode = main_for_draft
                            .read(cx)
                            .advanced_settings()
                            .send_on_ctrl_enter;
                        let should_send = match mode {
                            crate::settings::SendOnCtrlEnterMode::On => *secondary,
                            crate::settings::SendOnCtrlEnterMode::Off
                            | crate::settings::SendOnCtrlEnterMode::CodeBlocksOnly => !*secondary,
                        };
                        if should_send {
                            this.send_channel_message(window, cx);
                        }
                    }
                    _ => {}
                },
            ));

            let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search..."));
            subscriptions.push(cx.subscribe_in(
                &search_input,
                window,
                move |this, state, event: &InputEvent, _window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        let q = state.read(cx).value().to_string();
                        this.submit_inline_search(q, cx);
                    }
                },
            ));
            (Some(input), Some(search_input))
        } else {
            (None, None)
        };

        let thread_input = if let PopoutTarget::Thread { root_post_id, .. } = &target {
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder("Reply to this thread...");
                if let Some(d) = initial_draft {
                    state.set_value(d.text, window, cx);
                }
                state
            });
            let main_for_draft = main_app.clone();
            let sid = server_id.clone();
            let draft_key = format!("thread:{root_post_id}");
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, state, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let text = state.read(cx).value().to_string();
                        let draft = ComposerDraft {
                            text,
                            ..Default::default()
                        };
                        let _ = main_for_draft.update(cx, |app, cx| {
                            app.save_shared_draft(&sid, draft_key.clone(), draft, cx);
                        });
                    }
                    InputEvent::PressEnter { secondary, .. } => {
                        let mode = main_for_draft
                            .read(cx)
                            .advanced_settings()
                            .send_on_ctrl_enter;
                        let should_send = match mode {
                            crate::settings::SendOnCtrlEnterMode::On => *secondary,
                            crate::settings::SendOnCtrlEnterMode::Off
                            | crate::settings::SendOnCtrlEnterMode::CodeBlocksOnly => !*secondary,
                        };
                        if should_send {
                            this.send_thread_reply(window, cx);
                        }
                    }
                    _ => {}
                },
            ));
            Some(input)
        } else {
            None
        };

        let mut app = Self {
            main_app,
            view_id,
            server_id,
            target,
            title,
            menu_open: false,
            app_menu_ui: app_menu::AppMenuUiState::default(),
            scroller: ScrollHandle::new(),
            rhs_scroller: ScrollHandle::new(),
            channel_posts: initial_channel_posts,
            channel_loading: false,
            channel_error: None,
            channel_input,
            channel_sending: false,
            channel_send_error: None,
            inline_rhs_mode: RhsMode::Closed,
            inline_search_input,
            inline_search_query: String::new(),
            thread_state: initial_thread,
            thread_input,
            thread_sending: false,
            thread_error: None,
            rhs_results: initial_rhs,
            rhs_loading: false,
            rhs_error: None,
            url_preview: links::UrlPreviewState::default(),
            url_hover_bridge: links::UrlHoverBridge::default(),
            _subscriptions: subscriptions,
        };
        app.refresh_content(cx);
        app
    }

    pub(crate) fn set_title(
        &mut self,
        title: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.title = title.clone();
        if let Some(w) = window {
            w.set_window_title(&title);
        }
        cx.notify();
    }

    pub(crate) fn apply_shared_draft(
        &mut self,
        draft_key: &str,
        draft: Option<ComposerDraft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_input = match &self.target {
            PopoutTarget::Channel { channel_id, .. }
                if draft_key == format!("channel:{channel_id}") =>
            {
                self.channel_input.as_ref()
            }
            PopoutTarget::Thread { root_post_id, .. }
                if draft_key == format!("thread:{root_post_id}") =>
            {
                self.thread_input.as_ref()
            }
            PopoutTarget::Channel { .. } => self
                .thread_state
                .as_ref()
                .filter(|t| draft_key == format!("thread:{}", t.root_post_id))
                .and(self.thread_input.as_ref()),
            _ => None,
        };
        let Some(input) = target_input else {
            return;
        };
        let next_text = draft.map(|d| d.text).unwrap_or_default();
        let current = input.read(cx).value().to_string();
        if current != next_text {
            input.update(cx, |state, cx| {
                state.set_value(next_text, window, cx);
            });
            cx.notify();
        }
    }

    pub(crate) fn flush_draft_to_main(&self, cx: &mut App) {
        let sid = self.server_id.clone();
        if let PopoutTarget::Channel { channel_id, .. } = &self.target
            && let Some(input) = self.channel_input.as_ref()
        {
            let text = input.read(cx).value().to_string();
            let key = format!("channel:{channel_id}");
            let draft = ComposerDraft {
                text,
                ..Default::default()
            };
            let _ = self.main_app.update(cx, |app, cx| {
                app.save_shared_draft(&sid, key, draft, cx);
            });
        }
        let thread_root = match &self.target {
            PopoutTarget::Thread { root_post_id, .. } => Some(root_post_id.clone()),
            PopoutTarget::Channel { .. } => {
                self.thread_state.as_ref().map(|t| t.root_post_id.clone())
            }
            _ => None,
        };
        if let Some(root_post_id) = thread_root
            && let Some(input) = self.thread_input.as_ref()
        {
            let text = input.read(cx).value().to_string();
            let key = format!("thread:{root_post_id}");
            let draft = ComposerDraft {
                text,
                ..Default::default()
            };
            let _ = self.main_app.update(cx, |app, cx| {
                app.save_shared_draft(&sid, key, draft, cx);
            });
        }
    }

    pub(crate) fn clear_url_preview(&mut self, cx: &mut Context<Self>) {
        if self.url_preview.clear() {
            cx.notify();
        }
    }

    pub(crate) fn on_link_hover(
        &mut self,
        raw_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server_url) = self
            .main_app
            .read(cx)
            .server_runtime
            .server_by_id(&self.server_id)
            .map(|e| e.url.clone())
        else {
            self.clear_url_preview(cx);
            return;
        };
        let was_visible = self.url_preview.visible_url().is_some();
        let next_gen = self.url_preview.on_hover(raw_url, &server_url);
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

    pub(crate) fn apply_ws_event(&mut self, event: &WebSocketEvent, cx: &mut Context<Self>) {
        let mut changed = false;
        // Update Channel timeline when hosting a Channel/DM popout.
        if let PopoutTarget::Channel { channel_id, .. } = &self.target {
            match event {
                WebSocketEvent::Posted(posted) if posted.post.channel_id == *channel_id => {
                    if !self.channel_posts.iter().any(|p| p.id == posted.post.id) {
                        self.channel_posts.push(posted.post.clone());
                        self.scroller.scroll_to_bottom();
                        changed = true;
                    }
                }
                WebSocketEvent::PostEdited(post) if post.channel_id == *channel_id => {
                    for existing in &mut self.channel_posts {
                        if existing.id == post.id {
                            *existing = post.clone();
                            changed = true;
                        }
                    }
                }
                WebSocketEvent::PostDeleted(deleted) => {
                    let before = self.channel_posts.len();
                    self.channel_posts.retain(|p| p.id != deleted.id);
                    if self.channel_posts.len() != before {
                        changed = true;
                    }
                }
                _ => {}
            }
            // Keep inline RHS thread/list live-synced too.
            match (self.inline_rhs_mode, event) {
                (RhsMode::Thread, WebSocketEvent::Posted(posted)) => {
                    if let Some(thread) = self.thread_state.as_mut()
                        && append_realtime_post_to_thread(thread, posted.post.clone())
                    {
                        self.rhs_scroller.scroll_to_bottom();
                        changed = true;
                    }
                }
                (RhsMode::Thread, WebSocketEvent::PostEdited(post)) => {
                    if let Some(thread) = self.thread_state.as_mut()
                        && apply_post_edited_to_thread(thread, post)
                    {
                        changed = true;
                    }
                }
                (RhsMode::Thread, WebSocketEvent::PostDeleted(deleted)) => {
                    if let Some(thread) = self.thread_state.as_mut()
                        && apply_post_deleted_to_thread(thread, &deleted.id)
                    {
                        changed = true;
                    }
                }
                (
                    mode @ (RhsMode::RecentMentions
                    | RhsMode::SavedMessages
                    | RhsMode::SearchResults),
                    WebSocketEvent::Posted(posted),
                ) => {
                    if apply_posted_to_rhs_list(mode, &mut self.rhs_results, &posted.post) {
                        changed = true;
                    }
                }
                (_, WebSocketEvent::PostEdited(edited)) => {
                    for item in &mut self.rhs_results {
                        if item.post.id == edited.id {
                            item.post = edited.clone();
                            changed = true;
                        }
                    }
                }
                (_, WebSocketEvent::PostDeleted(deleted)) => {
                    let before = self.rhs_results.len();
                    self.rhs_results.retain(|i| i.post.id != deleted.id);
                    if self.rhs_results.len() != before {
                        changed = true;
                    }
                }
                _ => {}
            }
            if changed {
                cx.notify();
            }
            return;
        }
        match (&mut self.target, event) {
            (PopoutTarget::Thread { .. }, WebSocketEvent::Posted(posted)) => {
                if let Some(thread) = self.thread_state.as_mut()
                    && append_realtime_post_to_thread(thread, posted.post.clone())
                {
                    self.scroller.scroll_to_bottom();
                    changed = true;
                }
            }
            (PopoutTarget::Thread { .. }, WebSocketEvent::PostEdited(post)) => {
                if let Some(thread) = self.thread_state.as_mut()
                    && apply_post_edited_to_thread(thread, post)
                {
                    changed = true;
                }
            }
            (PopoutTarget::Thread { .. }, WebSocketEvent::PostDeleted(deleted)) => {
                if let Some(thread) = self.thread_state.as_mut()
                    && apply_post_deleted_to_thread(thread, &deleted.id)
                {
                    changed = true;
                }
            }
            (target, WebSocketEvent::Posted(posted)) => {
                let mode = target_rhs_mode(target);
                if apply_posted_to_rhs_list(mode, &mut self.rhs_results, &posted.post) {
                    changed = true;
                }
            }
            (_, WebSocketEvent::PostEdited(edited)) => {
                for item in &mut self.rhs_results {
                    if item.post.id == edited.id {
                        item.post = edited.clone();
                        changed = true;
                    }
                }
            }
            (_, WebSocketEvent::PostDeleted(deleted)) => {
                let before = self.rhs_results.len();
                self.rhs_results.retain(|i| i.post.id != deleted.id);
                if self.rhs_results.len() != before {
                    changed = true;
                }
            }
            (PopoutTarget::SavedMessages { .. }, WebSocketEvent::PreferencesChanged(prefs)) => {
                if self.apply_saved_preference_sync(prefs, false, cx) {
                    changed = true;
                }
            }
            (PopoutTarget::SavedMessages { .. }, WebSocketEvent::PreferencesDeleted(prefs)) => {
                if self.apply_saved_preference_sync(prefs, true, cx) {
                    changed = true;
                }
            }
            _ => {}
        }
        if changed {
            cx.notify();
        }
    }

    fn apply_saved_preference_sync(
        &mut self,
        prefs: &[Preference],
        deleted: bool,
        cx: &App,
    ) -> bool {
        let mut changed = false;
        let app = self.main_app.read(cx);
        for pref in prefs {
            if pref.category != "flagged_post" {
                continue;
            }
            let saved = !deleted && pref.value == "true";
            if !saved {
                let before = self.rhs_results.len();
                self.rhs_results.retain(|i| i.post.id != pref.name);
                if self.rhs_results.len() != before {
                    changed = true;
                }
            } else if !self.rhs_results.iter().any(|i| i.post.id == pref.name)
                && let Some(post) = app.find_post_in_server(&self.server_id, &pref.name)
            {
                self.rhs_results.insert(
                    0,
                    SearchResultItem {
                        post,
                        matches: Vec::new(),
                    },
                );
                changed = true;
            }
        }
        changed
    }

    fn refresh_content(&mut self, cx: &mut Context<Self>) {
        let Some((mm, session, known_user_ids, tz_offset)) = ({
            let app = self.main_app.read(cx);
            app.server_session_for(&self.server_id).and_then(|mm| {
                let session = app
                    .server_runtime
                    .session_for_server(&self.server_id)?
                    .clone();
                let known_ids = app
                    .workspace_caches
                    .get(&self.server_id)
                    .map(|c| c.users_by_id.keys().cloned().collect())
                    .unwrap_or_default();
                let tz_offset = time_zone_offset_seconds(&app.display_settings().timezone);
                Some((mm, session, known_ids, tz_offset))
            })
        }) else {
            return;
        };

        let server_id = self.server_id.clone();
        match self.target.clone() {
            PopoutTarget::Channel { channel_id, .. } => {
                self.channel_loading = true;
                self.channel_error = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let ch_id = channel_id.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let query = ChannelPostsQuery {
                                channel_id: &ch_id,
                                before_post_id: None,
                                per_page: 60,
                                include_stats: true,
                                known_user_ids: &known_user_ids,
                                gm_usernames_to_resolve: &[],
                            };
                            mm.channels().posts(&query).map_err(|e| e.to_string())
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.channel_loading = false;
                        match result {
                            Ok(payload) => {
                                let mut posts: Vec<Post> = payload
                                    .post_list
                                    .order
                                    .iter()
                                    .filter_map(|id| payload.post_list.posts.get(id).cloned())
                                    .collect();
                                posts.reverse();
                                this.channel_posts = posts;
                                this.channel_error = None;
                                let _ = this.main_app.update(cx, |app, cx| {
                                    app.merge_channel_posts_for_server(
                                        &server_id,
                                        &channel_id,
                                        payload.post_list.posts,
                                        payload.post_list.order,
                                        payload.users,
                                        payload.stats,
                                        cx,
                                    );
                                });
                                this.scroller.scroll_to_bottom();
                            }
                            Err(err) => {
                                this.channel_error = Some(err.into());
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            PopoutTarget::Thread { root_post_id, .. } => {
                if let Some(t) = self.thread_state.as_mut() {
                    t.is_loading = true;
                    t.error = None;
                }
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let root_id = root_post_id.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            mm.posts()
                                .thread(&root_id, &known_user_ids)
                                .map_err(|e| e.to_string())
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| match result {
                        Ok(mut payload) => {
                            let users = std::mem::take(&mut payload.users);
                            let _ = this.main_app.update(cx, |app, cx| {
                                app.merge_users_for_server(&server_id, users, cx);
                            });
                            if let Some(thread) = this.thread_state.as_mut() {
                                thread.is_loading = false;
                                thread.error = None;
                                thread.posts_by_id = payload.post_list.posts;
                                let mut ids: Vec<String> =
                                    thread.posts_by_id.keys().cloned().collect();
                                ids.sort_by_key(|id| {
                                    let create_at = thread
                                        .posts_by_id
                                        .get(id)
                                        .map(|p| p.create_at)
                                        .unwrap_or(0);
                                    (if id == &root_post_id { 0 } else { 1 }, create_at)
                                });
                                thread.chronological_ids = ids;
                            }
                            this.scroller.scroll_to_bottom();
                            cx.notify();
                        }
                        Err(err) => {
                            if let Some(thread) = this.thread_state.as_mut() {
                                thread.is_loading = false;
                                thread.error = Some(err.into());
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            PopoutTarget::RecentMentions {
                team_id,
                is_cross_team,
            } => {
                let Some(terms) = build_recent_mentions_query(&session.user) else {
                    self.rhs_results.clear();
                    self.rhs_loading = false;
                    cx.notify();
                    return;
                };
                self.rhs_loading = true;
                self.rhs_error = None;
                cx.notify();
                let search_team_id = (!is_cross_team).then_some(team_id).flatten();
                let request = PostSearchRequest::recent_mentions(terms, tz_offset, 0);
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            mm.posts()
                                .search(search_team_id.as_deref(), &request, &known_user_ids)
                                .map_err(|e| e.to_string())
                        })
                        .await;
                    this.apply_rhs_fetch_result(result, server_id, cx);
                })
                .detach();
            }
            PopoutTarget::SavedMessages { .. } => {
                self.rhs_loading = true;
                self.rhs_error = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            mm.posts().saved(&known_user_ids).map_err(|e| e.to_string())
                        })
                        .await;
                    this.apply_rhs_fetch_result(result, server_id, cx);
                })
                .detach();
            }
            PopoutTarget::Search {
                query,
                search_team_id,
                is_cross_team,
                ..
            } => {
                if query.trim().is_empty() {
                    self.rhs_results.clear();
                    self.rhs_loading = false;
                    cx.notify();
                    return;
                }
                self.rhs_loading = true;
                self.rhs_error = None;
                cx.notify();
                let team_id = if is_cross_team { None } else { search_team_id };
                let request = PostSearchRequest {
                    terms: query,
                    is_or_search: false,
                    time_zone_offset: tz_offset,
                    include_deleted_channels: false,
                    page: 0,
                    per_page: crate::search::SEARCH_PAGE_SIZE,
                };
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            mm.posts()
                                .search(team_id.as_deref(), &request, &known_user_ids)
                                .map_err(|e| e.to_string())
                        })
                        .await;
                    this.apply_rhs_fetch_result(result, server_id, cx);
                })
                .detach();
            }
        }
    }

    fn send_channel_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let PopoutTarget::Channel { channel_id, .. } = &self.target else {
            return;
        };
        let Some(input) = self.channel_input.clone() else {
            return;
        };
        let message = input.read(cx).value().to_string();
        if message.trim().is_empty() || self.channel_sending {
            return;
        }
        let Some(mm) = self.main_app.read(cx).server_session_for(&self.server_id) else {
            return;
        };
        self.channel_sending = true;
        self.channel_send_error = None;
        cx.notify();

        let request = CreatePostRequest {
            channel_id: channel_id.clone(),
            message,
            root_id: None,
            file_ids: Vec::new(),
            metadata: None,
        };
        let server_id = self.server_id.clone();
        let draft_key = format!("channel:{channel_id}");
        let self_weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { mm.posts().create(&request).map_err(|e| e.to_string()) })
                    .await;
                let _ = cx.update(|window, cx| {
                    let _ = self_weak.update(cx, |this, cx| {
                        this.channel_sending = false;
                        match result {
                            Ok(post) => {
                                this.channel_send_error = None;
                                input.update(cx, |state, cx| {
                                    state.set_value("", window, cx);
                                });
                                let _ = this.main_app.update(cx, |app, cx| {
                                    app.remove_shared_draft(&server_id, &draft_key, cx);
                                });
                                if !this.channel_posts.iter().any(|p| p.id == post.id) {
                                    this.channel_posts.push(post);
                                }
                                this.scroller.scroll_to_bottom();
                            }
                            Err(err) => {
                                this.channel_send_error = Some(err.into());
                            }
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    fn toggle_inline_rhs(&mut self, mode: RhsMode, cx: &mut Context<Self>) {
        if self.inline_rhs_mode == mode {
            self.inline_rhs_mode = RhsMode::Closed;
            cx.notify();
            return;
        }
        self.inline_rhs_mode = mode;
        match mode {
            RhsMode::RecentMentions => self.fetch_inline_rhs_mentions(cx),
            RhsMode::SavedMessages => self.fetch_inline_rhs_saved(cx),
            RhsMode::SearchResults => {
                if !self.inline_search_query.trim().is_empty() {
                    let q = self.inline_search_query.clone();
                    self.submit_inline_search(q, cx);
                } else {
                    self.rhs_results.clear();
                    self.rhs_loading = false;
                    self.rhs_error = None;
                }
            }
            RhsMode::Closed | RhsMode::Thread => {}
        }
        cx.notify();
    }

    fn open_inline_thread(
        &mut self,
        root_post: &Post,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PopoutTarget::Channel { channel_id, .. } = &self.target else {
            return;
        };
        let root_post_id = if root_post.root_id.is_empty() {
            root_post.id.clone()
        } else {
            root_post.root_id.clone()
        };
        let mut posts = HashMap::new();
        let mut order = Vec::new();
        if let Some(root) = self.channel_posts.iter().find(|p| p.id == root_post_id) {
            posts.insert(root.id.clone(), root.clone());
            order.push(root.id.clone());
        } else if root_post.id == root_post_id {
            posts.insert(root_post.id.clone(), root_post.clone());
            order.push(root_post.id.clone());
        }
        self.thread_state = Some(ActiveThreadState {
            channel_id: channel_id.clone(),
            root_post_id: root_post_id.clone(),
            posts_by_id: posts,
            chronological_ids: order,
            is_loading: true,
            error: None,
        });
        self.inline_rhs_mode = RhsMode::Thread;

        let initial_draft = self
            .main_app
            .read(cx)
            .server_runtime
            .draft(&self.server_id, &format!("thread:{root_post_id}"))
            .cloned();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Reply to this thread...");
            if let Some(d) = initial_draft {
                state.set_value(d.text, window, cx);
            }
            state
        });
        let main_for_draft = self.main_app.clone();
        let sid = self.server_id.clone();
        let draft_key = format!("thread:{root_post_id}");
        self._subscriptions.push(cx.subscribe_in(
            &input,
            window,
            move |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let text = state.read(cx).value().to_string();
                    let draft = ComposerDraft {
                        text,
                        ..Default::default()
                    };
                    let _ = main_for_draft.update(cx, |app, cx| {
                        app.save_shared_draft(&sid, draft_key.clone(), draft, cx);
                    });
                }
                InputEvent::PressEnter { secondary, .. } => {
                    let mode = main_for_draft
                        .read(cx)
                        .advanced_settings()
                        .send_on_ctrl_enter;
                    let should_send = match mode {
                        crate::settings::SendOnCtrlEnterMode::On => *secondary,
                        crate::settings::SendOnCtrlEnterMode::Off
                        | crate::settings::SendOnCtrlEnterMode::CodeBlocksOnly => !*secondary,
                    };
                    if should_send {
                        this.send_thread_reply(window, cx);
                    }
                }
                _ => {}
            },
        ));
        self.thread_input = Some(input);
        cx.notify();

        self.fetch_inline_thread(root_post_id, cx);
    }

    fn fetch_inline_thread(&mut self, root_post_id: String, cx: &mut Context<Self>) {
        if let Some(thread) = self.thread_state.as_mut()
            && thread.root_post_id == root_post_id
        {
            thread.is_loading = true;
            thread.error = None;
            cx.notify();
        }
        let Some((mm, known_user_ids)) = ({
            let app = self.main_app.read(cx);
            app.server_session_for(&self.server_id).map(|mm| {
                let ids = app
                    .workspace_caches
                    .get(&self.server_id)
                    .map(|c| c.users_by_id.keys().cloned().collect())
                    .unwrap_or_default();
                (mm, ids)
            })
        }) else {
            return;
        };
        let server_id = self.server_id.clone();
        cx.spawn(async move |this, cx| {
            let root_id = root_post_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.posts()
                        .thread(&root_id, &known_user_ids)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(mut payload) => {
                    let users = std::mem::take(&mut payload.users);
                    let _ = this.main_app.update(cx, |app, cx| {
                        app.merge_users_for_server(&server_id, users, cx);
                    });
                    if let Some(thread) = this.thread_state.as_mut()
                        && thread.root_post_id == root_post_id
                    {
                        thread.is_loading = false;
                        thread.error = None;
                        thread.posts_by_id = payload.post_list.posts;
                        let mut ids: Vec<String> = thread.posts_by_id.keys().cloned().collect();
                        ids.sort_by_key(|id| {
                            let create_at =
                                thread.posts_by_id.get(id).map(|p| p.create_at).unwrap_or(0);
                            (if id == &root_post_id { 0 } else { 1 }, create_at)
                        });
                        thread.chronological_ids = ids;
                    }
                    this.rhs_scroller.scroll_to_bottom();
                    cx.notify();
                }
                Err(err) => {
                    if let Some(thread) = this.thread_state.as_mut() {
                        thread.is_loading = false;
                        thread.error = Some(err.into());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn refresh_rhs_or_thread(&mut self, cx: &mut Context<Self>) {
        if matches!(self.target, PopoutTarget::Channel { .. }) {
            match self.inline_rhs_mode {
                RhsMode::RecentMentions => self.fetch_inline_rhs_mentions(cx),
                RhsMode::SavedMessages => self.fetch_inline_rhs_saved(cx),
                RhsMode::SearchResults => {
                    let q = self.inline_search_query.clone();
                    self.submit_inline_search(q, cx);
                }
                RhsMode::Thread => {
                    if let Some(root_id) =
                        self.thread_state.as_ref().map(|t| t.root_post_id.clone())
                    {
                        self.fetch_inline_thread(root_id, cx);
                    }
                }
                RhsMode::Closed => {}
            }
            cx.notify();
        } else {
            self.refresh_content(cx);
        }
    }

    fn fetch_inline_rhs_mentions(&mut self, cx: &mut Context<Self>) {
        let Some((mm, session, known_user_ids, tz_offset)) = ({
            let app = self.main_app.read(cx);
            app.server_session_for(&self.server_id).and_then(|mm| {
                let session = app
                    .server_runtime
                    .session_for_server(&self.server_id)?
                    .clone();
                let ids = app
                    .workspace_caches
                    .get(&self.server_id)
                    .map(|c| c.users_by_id.keys().cloned().collect())
                    .unwrap_or_default();
                let tz = time_zone_offset_seconds(&app.display_settings().timezone);
                Some((mm, session, ids, tz))
            })
        }) else {
            return;
        };
        let Some(terms) = build_recent_mentions_query(&session.user) else {
            self.rhs_results.clear();
            self.rhs_loading = false;
            return;
        };
        self.rhs_loading = true;
        self.rhs_error = None;
        let server_id = self.server_id.clone();
        let request = PostSearchRequest::recent_mentions(terms, tz_offset, 0);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.posts()
                        .search(None, &request, &known_user_ids)
                        .map_err(|e| e.to_string())
                })
                .await;
            this.apply_rhs_fetch_result(result, server_id, cx);
        })
        .detach();
    }

    fn fetch_inline_rhs_saved(&mut self, cx: &mut Context<Self>) {
        let Some((mm, known_user_ids)) = ({
            let app = self.main_app.read(cx);
            app.server_session_for(&self.server_id).map(|mm| {
                let ids = app
                    .workspace_caches
                    .get(&self.server_id)
                    .map(|c| c.users_by_id.keys().cloned().collect())
                    .unwrap_or_default();
                (mm, ids)
            })
        }) else {
            return;
        };
        self.rhs_loading = true;
        self.rhs_error = None;
        let server_id = self.server_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mm.posts().saved(&known_user_ids).map_err(|e| e.to_string()) })
                .await;
            this.apply_rhs_fetch_result(result, server_id, cx);
        })
        .detach();
    }

    fn submit_inline_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.inline_search_query = query.clone();
        if query.trim().is_empty() {
            self.rhs_results.clear();
            self.rhs_loading = false;
            cx.notify();
            return;
        }
        let Some((mm, known_user_ids, tz_offset)) = ({
            let app = self.main_app.read(cx);
            app.server_session_for(&self.server_id).map(|mm| {
                let ids = app
                    .workspace_caches
                    .get(&self.server_id)
                    .map(|c| c.users_by_id.keys().cloned().collect())
                    .unwrap_or_default();
                let tz = time_zone_offset_seconds(&app.display_settings().timezone);
                (mm, ids, tz)
            })
        }) else {
            return;
        };
        self.rhs_loading = true;
        self.rhs_error = None;
        self.inline_rhs_mode = RhsMode::SearchResults;
        cx.notify();
        let server_id = self.server_id.clone();
        let team_id = self.target.team_id().map(str::to_string);
        let request = PostSearchRequest {
            terms: query,
            is_or_search: false,
            time_zone_offset: tz_offset,
            include_deleted_channels: false,
            page: 0,
            per_page: crate::search::SEARCH_PAGE_SIZE,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    mm.posts()
                        .search(team_id.as_deref(), &request, &known_user_ids)
                        .map_err(|e| e.to_string())
                })
                .await;
            this.apply_rhs_fetch_result(result, server_id, cx);
        })
        .detach();
    }

    fn send_thread_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (channel_id, root_post_id) = match &self.target {
            PopoutTarget::Thread {
                channel_id,
                root_post_id,
                ..
            } => (channel_id.clone(), root_post_id.clone()),
            PopoutTarget::Channel { .. } => {
                let Some(t) = self.thread_state.as_ref() else {
                    return;
                };
                (t.channel_id.clone(), t.root_post_id.clone())
            }
            _ => return,
        };
        let Some(input) = self.thread_input.clone() else {
            return;
        };
        let message = input.read(cx).value().to_string();
        if message.trim().is_empty() || self.thread_sending {
            return;
        }
        let Some(mm) = self.main_app.read(cx).server_session_for(&self.server_id) else {
            return;
        };
        self.thread_sending = true;
        self.thread_error = None;
        cx.notify();

        let request = CreatePostRequest {
            channel_id: channel_id.clone(),
            message,
            root_id: Some(root_post_id.clone()),
            file_ids: Vec::new(),
            metadata: None,
        };
        let server_id = self.server_id.clone();
        let draft_key = format!("thread:{root_post_id}");
        let self_weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { mm.posts().create(&request).map_err(|e| e.to_string()) })
                    .await;
                let _ = cx.update(|window, cx| {
                    let _ = self_weak.update(cx, |this, cx| {
                        this.thread_sending = false;
                        match result {
                            Ok(post) => {
                                this.thread_error = None;
                                input.update(cx, |state, cx| {
                                    state.set_value("", window, cx);
                                });
                                let _ = this.main_app.update(cx, |app, cx| {
                                    app.remove_shared_draft(&server_id, &draft_key, cx);
                                });
                                if let Some(thread) = this.thread_state.as_mut() {
                                    append_realtime_post_to_thread(thread, post);
                                }
                                if matches!(this.target, PopoutTarget::Channel { .. }) {
                                    this.rhs_scroller.scroll_to_bottom();
                                } else {
                                    this.scroller.scroll_to_bottom();
                                }
                            }
                            Err(err) => {
                                this.thread_error = Some(err.into());
                            }
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    fn close_this_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_draft_to_main(cx);
        let vid = self.view_id.clone();
        let _ = self.main_app.update(cx, |app, cx| {
            app.handle_popout_window_closed(&vid, cx);
        });
        window.remove_window();
    }

    fn move_to_main_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.flush_draft_to_main(cx);
        let vid = self.view_id.clone();
        let _ = self.main_app.update(cx, |app, cx| {
            app.dock_popout_to_main(&vid, cx);
        });
        window.remove_window();
    }

    fn copy_link(&mut self, cx: &mut Context<Self>) {
        self.menu_open = false;
        let vid = self.view_id.clone();
        let _ = self.main_app.update(cx, |app, cx| {
            app.copy_popout_link(&vid, cx);
        });
        cx.notify();
    }

    fn menu_mode(&self, window: &Window) -> app_menu::TitleBarMenuMode {
        let use_server_decorations = matches!(window.window_decorations(), Decorations::Server);
        app_menu::TitleBarMenuMode::for_window(
            app_menu::MenuPlatform::current(),
            use_server_decorations,
        )
    }

    fn can_copy_link(&self, cx: &App) -> bool {
        self.main_app.read(cx).can_copy_popout_link(&self.view_id)
    }

    fn open_popout_menu(
        &mut self,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_copy = self.can_copy_link(cx);
        let menu = app_menu::build_popout_gpui_menu(can_copy);
        NativeMenu::from(menu).show(origin, window, cx);
    }

    fn toggle_title_bar_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.app_menu_ui.reset_alt_tracker();
        match self.menu_mode(window) {
            app_menu::TitleBarMenuMode::SystemMenuBar => {
                self.menu_open = !self.menu_open;
                cx.notify();
            }
            app_menu::TitleBarMenuMode::CustomTitleBarButton
            | app_menu::TitleBarMenuMode::AltToggledMenuBar => {
                let right_offset = popout_menu_right_offset(window, cx);
                let x = (window.bounds().size.width - right_offset - px(200.)).max(px(4.));
                self.open_popout_menu(point(x, TITLE_BAR_HEIGHT), window, cx);
            }
        }
    }

    fn focus_post_in_main(&self, post: &Post, cx: &mut Context<Self>) {
        let vid = self.view_id.clone();
        let post_id = post.id.clone();
        let channel_id = Some(post.channel_id.clone());
        let root_post_id = if post.root_id.is_empty() {
            self.target.thread_root_id().map(str::to_string)
        } else {
            Some(post.root_id.clone())
        };
        let _ = self.main_app.update(cx, |app, cx| {
            app.focus_reply_post_in_main(&vid, post_id, channel_id, root_post_id, cx);
        });
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let hover_bg = cx.theme().secondary_hover;
        let self_for_close_left = cx.entity().downgrade();
        let self_for_close_right = cx.entity().downgrade();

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
                        .gap_2()
                        .child(render_window_controls(
                            WindowControlSide::Left,
                            "popout-win-ctrl-left",
                            window,
                            cx,
                            move |window, cx| {
                                let _ = self_for_close_left.update(cx, |this, cx| {
                                    this.close_this_window(window, cx);
                                });
                            },
                        ))
                        .child(
                            Label::new(self.title.clone())
                                .text_xs()
                                .font_semibold()
                                .text_color(fg)
                                .truncate(),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_shrink_0()
                        .h_full()
                        .items_center()
                        .child(
                            div()
                                .id("popout-menu-btn")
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
                                    this.toggle_title_bar_menu(window, cx);
                                }))
                                .child(icon_px(AssetIconName::Ellipsis, 15., muted, cx)),
                        )
                        .child(render_window_controls(
                            WindowControlSide::Right,
                            "popout-win-ctrl-right",
                            window,
                            cx,
                            move |window, cx| {
                                let _ = self_for_close_right.update(cx, |this, cx| {
                                    this.close_this_window(window, cx);
                                });
                            },
                        )),
                ),
        )
    }

    fn render_menu_overlay(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let right_offset = popout_menu_right_offset(window, cx);
        let model = app_menu::build_popout_menu_model(self.can_copy_link(cx));
        let mut panel = div()
            .v_flex()
            .absolute()
            .top(TITLE_BAR_HEIGHT + px(2.))
            .right(right_offset)
            .w(rem(210.))
            .py_1()
            .rounded(rem(8.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for entry in model.items {
            match entry {
                app_menu::MenuEntry::Separator => {
                    panel = panel.child(div().my_1().h(px(1.)).w_full().bg(cx.theme().border));
                }
                app_menu::MenuEntry::Command {
                    label,
                    command,
                    disabled,
                    ..
                } => {
                    let (id, ic) = match command {
                        app_menu::MenuCommand::PopoutMoveToMainWindow => {
                            ("popout-menu-move-main", AssetIconName::CornerDownRight)
                        }
                        app_menu::MenuCommand::PopoutCopyLink => {
                            ("popout-menu-copy-link", AssetIconName::Link)
                        }
                        app_menu::MenuCommand::CloseWindow => {
                            ("popout-menu-close", AssetIconName::X)
                        }
                        _ => continue,
                    };
                    panel = panel.child(self.render_menu_item(
                        id,
                        ic,
                        label,
                        disabled,
                        cx.listener(move |this, _, window, cx| {
                            if disabled {
                                return;
                            }
                            match command {
                                app_menu::MenuCommand::PopoutMoveToMainWindow => {
                                    this.move_to_main_window(window, cx);
                                }
                                app_menu::MenuCommand::PopoutCopyLink => {
                                    this.copy_link(cx);
                                }
                                app_menu::MenuCommand::CloseWindow => {
                                    this.close_this_window(window, cx);
                                }
                                _ => {}
                            }
                        }),
                        cx,
                    ));
                }
                app_menu::MenuEntry::Edit { .. } => {}
            }
        }

        div()
            .id("popout-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.menu_open = false;
                    cx.notify();
                }),
            )
            .child(panel)
    }

    fn render_menu_item(
        &self,
        id: &'static str,
        ic: AssetIconName,
        label: String,
        disabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> impl IntoElement {
        let fg = if disabled {
            cx.theme().muted_foreground
        } else {
            cx.theme().foreground
        };
        div()
            .id(id)
            .h_flex()
            .w_full()
            .px_3()
            .py_1p5()
            .gap_2()
            .items_center()
            .when(!disabled, |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary_hover))
            })
            .on_click(on_click)
            .child(icon(ic, 14., cx.theme().muted_foreground, cx))
            .child(Label::new(label).text_sm().text_color(fg))
    }

    fn render_post_markdown(
        &self,
        id: SharedString,
        message: String,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let click_main = self.main_app.clone();
        let click_sid = self.server_id.clone();
        let hover_self = cx.entity().downgrade();
        let hover_bridge = self.url_hover_bridge.clone();

        TextView::markdown(id, message)
            .selectable(true)
            .on_link_click(move |url, event, _window, cx| {
                let is_middle = matches!(
                    event,
                    ClickEvent::Mouse(mouse) if mouse.down.button == MouseButton::Middle
                );
                let mods = event.modifiers();
                let open_mode = links::link_open_mode(
                    is_middle,
                    mods.control,
                    mods.platform,
                    cfg!(target_os = "macos"),
                );
                let _ = click_main.update(cx, |app, cx| {
                    app.handle_popout_link_click(&click_sid, url.as_ref(), open_mode, cx);
                });
            })
            .link_tooltip(move |url, window, cx| {
                let hover_self = hover_self.clone();
                links::create_link_hover_tooltip_with_handler(
                    url.clone(),
                    hover_bridge.clone(),
                    move |raw_url, window, cx| {
                        let _ = hover_self.update(cx, |this, cx| {
                            this.on_link_hover(raw_url, window, cx);
                        });
                    },
                    window,
                    cx,
                )
            })
    }

    fn render_channel_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.main_app.read(cx);
        let display = app.display_settings();
        let tz = &display.timezone;
        let name_format = display.teammate_name_display.as_str();
        let military_time = display.use_military_time;
        let empty_users = HashMap::new();
        let users = app
            .workspace_caches
            .get(&self.server_id)
            .map(|c| &c.users_by_id)
            .unwrap_or(&empty_users);

        let rows: Vec<AnyElement> = self
            .channel_posts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.delete_at == 0)
            .map(|(idx, post)| {
                let (author_name, initials, _) = resolve_post_author(post, users, name_format);
                let ts = format_post_time(post.create_at, tz, military_time);
                let avatar = app.avatar_image_for_server(&self.server_id, &post.user_id);
                let post_for_reply = post.clone();
                let body = self.render_post_markdown(
                    SharedString::from(format!("popout-ch-post-{idx}-{}", post.id)),
                    post.message.clone(),
                    cx,
                );

                div()
                    .id(("popout-ch-row", idx))
                    .h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_3()
                    .items_start()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .child(render_popout_avatar(avatar, &initials, 32., cx))
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_baseline()
                                            .gap_2()
                                            .child(
                                                Label::new(author_name)
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(cx.theme().foreground),
                                            )
                                            .child(
                                                Label::new(ts)
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground),
                                            ),
                                    )
                                    .child(
                                        Button::new(("popout-ch-reply", idx))
                                            .xsmall()
                                            .ghost()
                                            .tooltip("Reply in thread")
                                            .child(icon(
                                                AssetIconName::MessageSquare,
                                                14.,
                                                cx.theme().muted_foreground,
                                                cx,
                                            ))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_inline_thread(
                                                    &post_for_reply,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(body),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let is_loading = self.channel_loading;
        let is_empty = rows.is_empty();
        let ch_err = self.channel_error.clone();
        let header_title = self.title.clone();
        let rhs_mode = self.inline_rhs_mode;

        let main_column = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(cx.theme().background)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .h(rem(48.))
                    .px_4()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Label::new(header_title)
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .truncate(),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("popout-ch-rhs-search")
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Search")
                                    .child(icon(
                                        AssetIconName::Search,
                                        14.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_inline_rhs(RhsMode::SearchResults, cx);
                                    })),
                            )
                            .child(
                                Button::new("popout-ch-rhs-mentions")
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Recent Mentions")
                                    .child(icon(
                                        AssetIconName::AtSign,
                                        14.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_inline_rhs(RhsMode::RecentMentions, cx);
                                    })),
                            )
                            .child(
                                Button::new("popout-ch-rhs-saved")
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Saved Messages")
                                    .child(icon(
                                        AssetIconName::Bookmark,
                                        14.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_inline_rhs(RhsMode::SavedMessages, cx);
                                    })),
                            )
                            .child(
                                Button::new("popout-ch-refresh")
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Refresh")
                                    .child(icon(
                                        AssetIconName::RefreshCw,
                                        14.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_content(cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("popout-channel-scroll")
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.scroller)
                    .overflow_y_scrollbar()
                    .when(is_loading && is_empty, |this| {
                        this.items_center()
                            .justify_center()
                            .py_8()
                            .gap_2()
                            .child(icon(
                                AssetIconName::LoaderCircle,
                                18.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new("Loading messages...")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                    })
                    .when_some(ch_err, |this, err| {
                        this.child(
                            div()
                                .v_flex()
                                .m_4()
                                .p_3()
                                .gap_2()
                                .rounded(cx.theme().radius)
                                .border_1()
                                .border_color(cx.theme().danger)
                                .bg(cx.theme().secondary)
                                .child(Label::new(err).text_xs().text_color(cx.theme().danger))
                                .child(
                                    Button::new("popout-ch-retry")
                                        .xsmall()
                                        .label("Retry")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_content(cx);
                                        })),
                                ),
                        )
                    })
                    .children(rows),
            )
            .when_some(self.channel_input.as_ref(), |this, input| {
                this.child(
                    div()
                        .v_flex()
                        .w_full()
                        .p_3()
                        .gap_1p5()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .when_some(self.channel_send_error.as_ref(), |this, err| {
                            this.child(
                                Label::new(err.clone())
                                    .text_xs()
                                    .text_color(cx.theme().danger),
                            )
                        })
                        .child(
                            div()
                                .h_flex()
                                .w_full()
                                .gap_2()
                                .items_center()
                                .child(div().flex_1().min_w_0().child(Input::new(input)))
                                .child(
                                    Button::new("popout-ch-send")
                                        .small()
                                        .primary()
                                        .disabled(self.channel_sending)
                                        .child(icon(
                                            AssetIconName::SendHorizontal,
                                            14.,
                                            cx.theme().primary_foreground,
                                            cx,
                                        ))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.send_channel_message(window, cx);
                                        })),
                                ),
                        ),
                )
            });

        div()
            .h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(main_column)
            .when(rhs_mode != RhsMode::Closed, |this| {
                this.child(self.render_inline_rhs(rhs_mode, cx))
            })
    }

    fn render_inline_rhs(&self, mode: RhsMode, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = match mode {
            RhsMode::Thread => "Thread",
            RhsMode::SearchResults => "Search Results",
            RhsMode::RecentMentions => "Recent Mentions",
            RhsMode::SavedMessages => "Saved Messages",
            RhsMode::Closed => "",
        };
        div()
            .v_flex()
            .w(rem(POPOUT_RHS_WIDTH))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .h(rem(48.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Label::new(heading)
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground),
                    )
                    .child(
                        Button::new("popout-inline-rhs-close")
                            .xsmall()
                            .ghost()
                            .tooltip("Close")
                            .child(icon(AssetIconName::X, 14., cx.theme().muted_foreground, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.inline_rhs_mode = RhsMode::Closed;
                                cx.notify();
                            })),
                    ),
            )
            .when(mode == RhsMode::SearchResults, |this| {
                this.when_some(self.inline_search_input.as_ref(), |this, input| {
                    this.child(
                        div()
                            .p_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(Input::new(input)),
                    )
                })
            })
            .map(|this| match mode {
                RhsMode::Thread => this.child(self.render_thread_body(cx)),
                _ => this.child(self.render_rhs_list_body(cx)),
            })
    }

    fn render_thread_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.main_app.read(cx);
        let display = app.display_settings();
        let tz = &display.timezone;
        let name_format = display.teammate_name_display.as_str();
        let military_time = display.use_military_time;
        let users_by_id = app
            .workspace_caches
            .get(&self.server_id)
            .map(|c| &c.users_by_id);
        let empty_users = HashMap::new();
        let users = users_by_id.unwrap_or(&empty_users);

        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(thread) = self.thread_state.as_ref() {
            let total = thread.chronological_ids.len();
            for (idx, post_id) in thread.chronological_ids.iter().enumerate() {
                let Some(post) = thread.posts_by_id.get(post_id) else {
                    continue;
                };
                if post.delete_at > 0 && idx > 0 {
                    continue;
                }
                let (author_name, initials, _) = resolve_post_author(post, users, name_format);
                let ts = format_post_time(post.create_at, tz, military_time);
                let avatar = app.avatar_image_for_server(&self.server_id, &post.user_id);
                let post_clone = post.clone();

                rows.push(
                    div()
                        .id(("popout-thread-post", idx))
                        .h_flex()
                        .w_full()
                        .px_4()
                        .py_2p5()
                        .gap_3()
                        .items_start()
                        .hover(|s| s.bg(cx.theme().secondary))
                        .child(render_popout_avatar(avatar, &initials, 32., cx))
                        .child(
                            div()
                                .v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_baseline()
                                                .gap_2()
                                                .child(
                                                    Label::new(author_name)
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(cx.theme().foreground),
                                                )
                                                .child(
                                                    Label::new(ts)
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        )
                                        .child(
                                            Button::new(("popout-focus-post", idx))
                                                .xsmall()
                                                .ghost()
                                                .tooltip("Focus in main window")
                                                .child(icon(
                                                    AssetIconName::CornerDownRight,
                                                    14.,
                                                    cx.theme().muted_foreground,
                                                    cx,
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.focus_post_in_main(&post_clone, cx);
                                                })),
                                        ),
                                )
                                .child(if post.delete_at > 0 {
                                    Label::new("(message deleted)")
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .into_any_element()
                                } else {
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_sm()
                                        .text_color(cx.theme().foreground)
                                        .child(self.render_post_markdown(
                                            SharedString::from(format!(
                                                "popout-thread-post-{idx}-{}",
                                                post.id
                                            )),
                                            post.message.clone(),
                                            cx,
                                        ))
                                        .into_any_element()
                                }),
                        )
                        .into_any_element(),
                );

                if idx == 0 && total > 1 {
                    let count = total - 1;
                    let label = if count == 1 {
                        "1 reply".to_string()
                    } else {
                        format!("{count} replies")
                    };
                    rows.push(
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .px_4()
                            .py_1p5()
                            .gap_2()
                            .child(
                                Label::new(label)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(div().flex_1().h(px(1.)).bg(cx.theme().border))
                            .into_any_element(),
                    );
                }
            }
        }

        let is_loading = self.thread_state.as_ref().is_some_and(|t| t.is_loading);
        let thread_err = self.thread_state.as_ref().and_then(|t| t.error.clone());
        let thread_empty = rows.is_empty();

        let is_inline = matches!(self.target, PopoutTarget::Channel { .. });
        let thread_scroll_handle = if is_inline {
            &self.rhs_scroller
        } else {
            &self.scroller
        };

        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .bg(cx.theme().background)
            .child(
                div()
                    .id("popout-thread-scroll")
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(thread_scroll_handle)
                    .overflow_y_scrollbar()
                    .when(is_loading && thread_empty, |this| {
                        this.items_center()
                            .justify_center()
                            .py_8()
                            .gap_2()
                            .child(icon(
                                AssetIconName::LoaderCircle,
                                18.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new("Loading thread...")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                    })
                    .when_some(thread_err, |this, err| {
                        this.child(
                            div()
                                .v_flex()
                                .m_4()
                                .p_3()
                                .gap_2()
                                .rounded(cx.theme().radius)
                                .border_1()
                                .border_color(cx.theme().danger)
                                .bg(cx.theme().secondary)
                                .child(Label::new(err).text_xs().text_color(cx.theme().danger))
                                .child(
                                    Button::new("popout-retry-thread")
                                        .xsmall()
                                        .label("Retry")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_rhs_or_thread(cx);
                                        })),
                                ),
                        )
                    })
                    .children(rows),
            )
            .when_some(self.thread_input.as_ref(), |this, input| {
                this.child(
                    div()
                        .v_flex()
                        .w_full()
                        .p_3()
                        .gap_1p5()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .when_some(self.thread_error.as_ref(), |this, err| {
                            this.child(
                                Label::new(err.clone())
                                    .text_xs()
                                    .text_color(cx.theme().danger),
                            )
                        })
                        .child(
                            div()
                                .h_flex()
                                .w_full()
                                .gap_2()
                                .items_center()
                                .child(div().flex_1().min_w_0().child(Input::new(input)))
                                .child(
                                    Button::new("popout-send-reply")
                                        .small()
                                        .primary()
                                        .disabled(self.thread_sending)
                                        .child(icon(
                                            AssetIconName::SendHorizontal,
                                            14.,
                                            cx.theme().primary_foreground,
                                            cx,
                                        ))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.send_thread_reply(window, cx);
                                        })),
                                ),
                        ),
                )
            })
    }

    fn render_rhs_list_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.main_app.read(cx);
        let display = app.display_settings();
        let tz = &display.timezone;
        let name_format = display.teammate_name_display.as_str();
        let military_time = display.use_military_time;
        let empty_users = HashMap::new();
        let users = app
            .workspace_caches
            .get(&self.server_id)
            .map(|c| &c.users_by_id)
            .unwrap_or(&empty_users);

        let items: Vec<AnyElement> = self
            .rhs_results
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let post = &item.post;
                let (author_name, initials, _) = resolve_post_author(post, users, name_format);
                let ts = format_post_time(post.create_at, tz, military_time);
                let avatar = app.avatar_image_for_server(&self.server_id, &post.user_id);
                let post_clone = post.clone();

                div()
                    .id(("popout-rhs-item", idx))
                    .v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.focus_post_in_main(&post_clone, cx);
                    }))
                    .child(
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(render_popout_avatar(avatar, &initials, 24., cx))
                                    .child(
                                        Label::new(author_name)
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(cx.theme().foreground),
                                    )
                                    .child(
                                        Label::new(ts)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                Label::new("Jump")
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().primary),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .child(self.render_post_markdown(
                                SharedString::from(format!("popout-rhs-post-{idx}-{}", post.id)),
                                post.message.clone(),
                                cx,
                            )),
                    )
                    .into_any_element()
            })
            .collect();

        let (header_label, empty_label) = match &self.target {
            PopoutTarget::Channel { .. } => match self.inline_rhs_mode {
                RhsMode::RecentMentions => ("Recent Mentions".to_string(), "No recent mentions."),
                RhsMode::SavedMessages => ("Saved Messages".to_string(), "No saved messages yet."),
                RhsMode::SearchResults => (
                    if self.inline_search_query.trim().is_empty() {
                        "Search".to_string()
                    } else {
                        format!("Search: {}", self.inline_search_query)
                    },
                    "No results found.",
                ),
                RhsMode::Thread => ("Thread".to_string(), "No results found."),
                RhsMode::Closed => (self.title.clone(), "No results found."),
            },
            PopoutTarget::RecentMentions { .. } => {
                ("Recent Mentions".to_string(), "No recent mentions.")
            }
            PopoutTarget::SavedMessages { .. } => {
                ("Saved Messages".to_string(), "No saved messages yet.")
            }
            PopoutTarget::Search { query, .. } => (format!("Search: {query}"), "No results found."),
            PopoutTarget::Thread { .. } => ("Thread".to_string(), "No results found."),
        };

        let is_inline = matches!(self.target, PopoutTarget::Channel { .. });
        let list_scroll_handle = if is_inline {
            &self.rhs_scroller
        } else {
            &self.scroller
        };

        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .bg(cx.theme().background)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .h(rem(44.))
                    .px_4()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Label::new(header_label)
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground),
                    )
                    .child(
                        Button::new("popout-refresh-rhs")
                            .xsmall()
                            .ghost()
                            .tooltip("Refresh")
                            .child(icon(
                                AssetIconName::RefreshCw,
                                14.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_rhs_or_thread(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("popout-rhs-scroll")
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(list_scroll_handle)
                    .overflow_y_scrollbar()
                    .when(self.rhs_loading && items.is_empty(), |this| {
                        this.items_center()
                            .justify_center()
                            .py_8()
                            .gap_2()
                            .child(icon(
                                AssetIconName::LoaderCircle,
                                18.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new("Loading...")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                    })
                    .when_some(self.rhs_error.as_ref(), |this, err| {
                        this.child(
                            div()
                                .v_flex()
                                .m_4()
                                .p_3()
                                .gap_2()
                                .rounded(cx.theme().radius)
                                .border_1()
                                .border_color(cx.theme().danger)
                                .bg(cx.theme().secondary)
                                .child(
                                    Label::new(err.clone())
                                        .text_xs()
                                        .text_color(cx.theme().danger),
                                )
                                .child(
                                    Button::new("popout-retry-rhs")
                                        .xsmall()
                                        .label("Retry")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_content(cx);
                                        })),
                                ),
                        )
                    })
                    .when(
                        !self.rhs_loading && self.rhs_error.is_none() && items.is_empty(),
                        |this| {
                            this.items_center().justify_center().py_10().child(
                                Label::new(empty_label)
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        },
                    )
                    .children(items),
            )
    }
}

trait PopoutWeakExt {
    fn apply_rhs_fetch_result(
        self,
        result: Result<crate::mattermost::PostSearchPayload, String>,
        server_id: ServerId,
        cx: &mut AsyncApp,
    );
}

impl PopoutWeakExt for WeakEntity<PopoutWindowApp> {
    fn apply_rhs_fetch_result(
        self,
        result: Result<crate::mattermost::PostSearchPayload, String>,
        server_id: ServerId,
        cx: &mut AsyncApp,
    ) {
        let _ = self.update(cx, |this, cx| {
            this.rhs_loading = false;
            match result {
                Ok(mut payload) => {
                    let users = std::mem::take(&mut payload.users);
                    let _ = this.main_app.update(cx, |app, cx| {
                        app.merge_users_for_server(&server_id, users, cx);
                    });
                    this.rhs_error = None;
                    this.rhs_results = payload
                        .post_list
                        .order
                        .iter()
                        .filter_map(|id| payload.post_list.posts.get(id).cloned())
                        .filter(|p| p.delete_at == 0)
                        .map(|post| SearchResultItem {
                            post,
                            matches: Vec::new(),
                        })
                        .collect();
                }
                Err(err) => {
                    this.rhs_error = Some(err.into());
                }
            }
            cx.notify();
        });
    }
}

fn render_popout_avatar(
    avatar: Option<std::sync::Arc<gpui_kit::Image>>,
    initials: &str,
    size_px: f32,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(rem(size_px))
        .rounded_full()
        .overflow_hidden()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .flex_shrink_0()
        .child(match avatar {
            Some(image) => render_avatar_image(image),
            None => Label::new(initials.to_string())
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .into_any_element(),
        })
        .into_any_element()
}

fn target_rhs_mode(target: &PopoutTarget) -> RhsMode {
    match target {
        PopoutTarget::Channel { .. } => RhsMode::Closed,
        PopoutTarget::Thread { .. } => RhsMode::Thread,
        PopoutTarget::Search { .. } => RhsMode::SearchResults,
        PopoutTarget::RecentMentions { .. } => RhsMode::RecentMentions,
        PopoutTarget::SavedMessages { .. } => RhsMode::SavedMessages,
    }
}

fn popout_menu_right_offset(window: &Window, cx: &App) -> Pixels {
    let count = crate::icons::window_control_count(WindowControlSide::Right, window, cx);
    TITLE_BAR_HEIGHT * count as f32 + px(4.)
}

impl Render for PopoutWindowApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu_mode = self.menu_mode(window);
        let show_alt_menu_bar = self.app_menu_ui.is_menu_bar_visible(menu_mode);

        div()
            .v_flex()
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .on_mouse_move(cx.listener(|this, _, window, cx| {
                this.schedule_url_preview_unhover_check(window, cx);
            }))
            .on_modifiers_changed(cx.listener(
                move |this, event: &ModifiersChangedEvent, window, cx| {
                    let other_held =
                        event.control || event.shift || event.platform || event.function;
                    match this
                        .app_menu_ui
                        .handle_modifiers_changed(event.alt, other_held, menu_mode)
                    {
                        app_menu::AltMenuAction::None => {}
                        app_menu::AltMenuAction::OpenPopupMenu => {
                            let right_offset = popout_menu_right_offset(window, cx);
                            let x =
                                (window.bounds().size.width - right_offset - px(200.)).max(px(4.));
                            this.open_popout_menu(point(x, TITLE_BAR_HEIGHT), window, cx);
                        }
                        app_menu::AltMenuAction::ShowMenuBar
                        | app_menu::AltMenuAction::HideMenuBar => {
                            cx.notify();
                        }
                    }
                },
            ))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                this.app_menu_ui.handle_key_down(&event.keystroke.key);
                let ctx = KeyDispatchContext::Popout(PopoutWindowKeyContext {
                    menu_open: this.menu_open,
                    inline_rhs_open: this.inline_rhs_mode != RhsMode::Closed,
                });
                let Some(action) = resolve_key(&KeyInput::from_gpui(&event.keystroke), ctx) else {
                    if event.keystroke.key == "escape"
                        && this.app_menu_ui.is_menu_bar_visible(menu_mode)
                        && this.app_menu_ui.dismiss_menu_bar()
                    {
                        cx.notify();
                    }
                    return;
                };
                match action {
                    KeyAction::Quit => {
                        let _ = this.main_app.update(cx, |app, cx| {
                            app.quit_immediately(None, cx);
                        });
                    }
                    KeyAction::Zoom(zoom_shortcut) => {
                        let active_handle = window.window_handle();
                        let _ = this.main_app.update(cx, |app, cx| {
                            app.apply_zoom_shortcut(zoom_shortcut, Some(window), active_handle, cx);
                        });
                    }
                    KeyAction::ToggleFullscreen => {
                        window.toggle_fullscreen();
                    }
                    KeyAction::OpenDesktopSettings => {
                        let main_app = this.main_app.clone();
                        let main_handle = main_app.read(cx).main_window_handle;
                        cx.defer(move |cx| {
                            cx.activate(true);
                            let _ = main_handle.update(cx, |_, main_window, _| {
                                main_window.activate_window();
                            });
                            let _ = main_app.update(cx, |app, cx| {
                                app.open_desktop_settings(cx);
                            });
                        });
                    }
                    KeyAction::ClosePopoutWindow => {
                        this.close_this_window(window, cx);
                    }
                    KeyAction::ReloadPopout { .. } => {
                        this.refresh_content(cx);
                    }
                    KeyAction::DismissPopoutMenu => {
                        this.menu_open = false;
                        cx.notify();
                    }
                    KeyAction::DismissPopoutInlineRhs => {
                        this.inline_rhs_mode = RhsMode::Closed;
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(zoom::fixed_rem_size(self.render_title_bar(window, cx)))
            .when(show_alt_menu_bar, |this| {
                let fg = cx.theme().foreground;
                let hover_bg = cx.theme().secondary_hover;
                this.child(zoom::fixed_rem_size(
                    div()
                        .id("popout-alt-menu-bar")
                        .h_flex()
                        .w_full()
                        .h(px(28.))
                        .px_1()
                        .items_center()
                        .bg(cx.theme().title_bar)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .id("popout-alt-menu-trigger")
                                .h_flex()
                                .h(px(22.))
                                .px_2()
                                .items_center()
                                .rounded(cx.theme().radius)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.app_menu_ui.reset_alt_tracker();
                                    this.open_popout_menu(
                                        point(px(4.), TITLE_BAR_HEIGHT + px(28.)),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(Label::new("Popout Menu").text_xs().text_color(fg)),
                        ),
                ))
            })
            .map(|this| match self.target {
                PopoutTarget::Channel { .. } => this.child(self.render_channel_body(cx)),
                PopoutTarget::Thread { .. } => this.child(self.render_thread_body(cx)),
                PopoutTarget::Search { .. }
                | PopoutTarget::RecentMentions { .. }
                | PopoutTarget::SavedMessages { .. } => this.child(self.render_rhs_list_body(cx)),
            })
            .when_some(self.url_preview.visible_url(), |this, url| {
                this.child(links::render_url_preview_overlay(url, cx))
            })
            .when(self.menu_open, |this| {
                this.child(self.render_menu_overlay(window, cx))
            })
    }
}
