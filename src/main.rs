mod chat;
mod icons;
mod mattermost;
mod sidebar;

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
    LoginSuccess, MattermostUser, Preference, SidebarCategory, Team, TeamSidebarData,
    build_sidebar_sections,
};

pub(crate) struct LoginApp {
    server_input: Entity<InputState>,
    login_id_input: Entity<InputState>,
    password_input: Entity<InputState>,
    password_visible: bool,
    is_loading: bool,
    error_message: Option<SharedString>,
    pub(crate) session: Option<LoginSuccess>,
    pub(crate) teams: Vec<Team>,
    pub(crate) active_team_id: Option<String>,
    pub(crate) preferences: Vec<Preference>,
    pub(crate) sidebar_data: Option<TeamSidebarData>,
    pub(crate) sidebar_loading: bool,
    pub(crate) sidebar_error: Option<SharedString>,
    pub(crate) selected_channel_id: Option<String>,
    pub(crate) filter_input: Entity<InputState>,
    pub(crate) filter_query: String,
    pub(crate) unread_only: bool,
    pub(crate) chat_caches: HashMap<String, chat::ChannelChatCache>,
    pub(crate) users_by_id: HashMap<String, MattermostUser>,
    pub(crate) active_timeline: Arc<Vec<chat::TimelineRow>>,
    pub(crate) message_scroller: Entity<MessageScrollerState>,
    pub(crate) active_thread: Option<chat::ActiveThreadState>,
    _subscriptions: Vec<Subscription>,
}

impl LoginApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let server_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://mm.indianic.com")
                .default_value("https://mm.indianic.com")
        });
        let login_id_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Email or username"));
        let password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter your password")
                .masked(true)
        });
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find channels or DMs..."));
        let message_scroller =
            cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(ListAlignment::Bottom));

        let subscriptions = vec![
            cx.subscribe_in(&server_input, window, Self::on_input_event),
            cx.subscribe_in(&login_id_input, window, Self::on_input_event),
            cx.subscribe_in(&password_input, window, Self::on_input_event),
            cx.subscribe_in(&filter_input, window, Self::on_filter_event),
            cx.observe(&message_scroller, |_, _, cx| cx.notify()),
        ];

        Self {
            server_input,
            login_id_input,
            password_input,
            password_visible: false,
            is_loading: false,
            error_message: None,
            session: None,
            teams: Vec::new(),
            active_team_id: None,
            preferences: Vec::new(),
            sidebar_data: None,
            sidebar_loading: false,
            sidebar_error: None,
            selected_channel_id: None,
            filter_input,
            filter_query: String::new(),
            unread_only: false,
            chat_caches: HashMap::new(),
            users_by_id: HashMap::new(),
            active_timeline: Arc::new(Vec::new()),
            message_scroller,
            active_thread: None,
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

    fn submit_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_loading {
            return;
        }

        let server_url = self.server_input.read(cx).value().to_string();
        let login_id = self.login_id_input.read(cx).value().to_string();
        let password = self.password_input.read(cx).value().to_string();

        self.is_loading = true;
        self.error_message = None;
        cx.notify();

        let entity = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { mattermost::login(&server_url, &login_id, &password) })
                    .await;

                let _ = cx.update(|window, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.is_loading = false;
                        match result {
                            Ok(session) => {
                                this.error_message = None;
                                this.session = Some(session);
                                this.sidebar_loading = true;
                                this.sidebar_error = None;
                                window.resize(size(px(1200.0), px(780.0)));
                                this.load_initial_workspace(cx);
                            }
                            Err(err) => {
                                this.error_message = Some(err.into());
                            }
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    fn pick_initial_channel(data: &TeamSidebarData, session: &LoginSuccess) -> Option<String> {
        if let Some(town_square) = data
            .channels
            .iter()
            .find(|c| c.name == "town-square" && c.delete_at == 0)
        {
            return Some(town_square.id.clone());
        }
        let sections = build_sidebar_sections(data, &session.user, None, "", false);
        sections
            .into_iter()
            .flat_map(|s| s.items.into_iter())
            .map(|item| item.channel.id)
            .next()
    }

    fn load_initial_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };

        self.sidebar_loading = true;
        self.sidebar_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mattermost::fetch_initial_workspace(&session) })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.sidebar_loading = false;
                match result {
                    Ok(workspace) => {
                        this.teams = workspace.teams;
                        this.active_team_id = workspace.active_team_id;
                        this.preferences = workspace.preferences;
                        this.sidebar_error = None;
                        if let Some(sidebar) = &workspace.sidebar {
                            this.merge_users(
                                sidebar
                                    .users_by_id
                                    .iter()
                                    .map(|(k, v)| (k.clone(), v.clone())),
                            );
                        }
                        let initial_channel = match (&workspace.sidebar, &this.session) {
                            (Some(sidebar), Some(session)) => {
                                Self::pick_initial_channel(sidebar, session)
                            }
                            _ => None,
                        };
                        this.sidebar_data = workspace.sidebar;
                        if let Some(ch_id) = initial_channel {
                            this.select_channel(ch_id, cx);
                        } else {
                            this.selected_channel_id = None;
                            this.rebuild_active_timeline(false, cx);
                        }
                    }
                    Err(err) => {
                        this.sidebar_error = Some(err.into());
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
        self.active_thread = None;
        self.active_timeline = Arc::new(Vec::new());
        self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
        self.refresh_sidebar(cx);
    }

    pub(crate) fn refresh_sidebar(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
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
                .spawn(
                    async move { mattermost::fetch_team_sidebar(&session, &team_id, &preferences) },
                )
                .await;

            let _ = this.update(cx, |this, cx| {
                this.sidebar_loading = false;
                match result {
                    Ok(sidebar) => {
                        this.sidebar_error = None;
                        this.merge_users(
                            sidebar
                                .users_by_id
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone())),
                        );
                        let keep_selected = this
                            .selected_channel_id
                            .as_ref()
                            .is_some_and(|id| sidebar.channels.iter().any(|c| &c.id == id));
                        let picked = if !keep_selected && let Some(session) = &this.session {
                            Self::pick_initial_channel(&sidebar, session)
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
                    }
                    Err(err) => {
                        this.sidebar_error = Some(err.into());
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

        if let (Some(session), Some(team_id), Some(category)) = (
            self.session.clone(),
            self.active_team_id.clone(),
            updated_category,
        ) && !category.id.starts_with("local_")
        {
            cx.background_executor()
                .spawn(async move {
                    let _ = mattermost::update_sidebar_category(&session, &team_id, &category);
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

        if let (Some(session), Some(team_id)) = (self.session.clone(), self.active_team_id.clone())
        {
            let server_cats: Vec<SidebarCategory> = categories_to_persist
                .into_iter()
                .filter(|c| !c.id.starts_with("local_"))
                .collect();
            if !server_cats.is_empty() {
                cx.background_executor()
                    .spawn(async move {
                        for cat in server_cats {
                            let _ = mattermost::update_sidebar_category(&session, &team_id, &cat);
                        }
                    })
                    .detach();
            }
        }
    }

    pub(crate) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_query.clear();
        self.filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    fn merge_users(&mut self, users: impl IntoIterator<Item = (String, MattermostUser)>) {
        for (id, user) in users {
            if let Some(sidebar) = self.sidebar_data.as_mut() {
                sidebar.users_by_id.insert(id.clone(), user.clone());
            }
            self.users_by_id.insert(id, user);
        }
    }

    fn resolve_selected_channel_item(
        &self,
        channel_id: &str,
    ) -> Option<mattermost::SidebarChannelItem> {
        let session = self.session.as_ref()?;
        let data = self.sidebar_data.as_ref()?;
        let sections = build_sidebar_sections(data, &session.user, Some(channel_id), "", false);
        sections
            .into_iter()
            .flat_map(|s| s.items.into_iter())
            .find(|item| item.channel.id == channel_id)
    }

    fn rebuild_active_timeline(&mut self, preserve_anchor: bool, cx: &mut Context<Self>) {
        let Some(channel_id) = self.selected_channel_id.clone() else {
            self.active_timeline = Arc::new(Vec::new());
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };
        let (Some(session), Some(item), Some(cache)) = (
            self.session.as_ref(),
            self.resolve_selected_channel_item(&channel_id),
            self.chat_caches.get(&channel_id),
        ) else {
            self.active_timeline = Arc::new(Vec::new());
            self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
            return;
        };

        let prev_offset = self.message_scroller.read(cx).logical_scroll_top();
        let anchor_post_id = if preserve_anchor {
            self.active_timeline
                .get(prev_offset.item_ix)
                .and_then(|row| row.post_id().map(str::to_string))
        } else {
            None
        };

        let new_rows = chat::build_timeline_rows(
            cache,
            &item,
            &self.users_by_id,
            &session.user,
            &self.preferences,
        );
        let new_len = new_rows.len();
        self.active_timeline = Arc::new(new_rows);

        if let Some(anchor_id) = anchor_post_id
            && let Some(new_idx) = self
                .active_timeline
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
        } else {
            self.message_scroller.update(cx, |s, cx| {
                s.reset(new_len, cx);
            });
        }
    }

    pub(crate) fn select_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let prev_channel_id = self.selected_channel_id.clone();
        self.selected_channel_id = Some(channel_id.clone());
        self.active_thread = None;

        // Capture last_viewed_at before optimistically clearing unread counts so the
        // "New Messages" separator can be placed at the right boundary.
        let (is_unread, last_viewed_at) = self
            .sidebar_data
            .as_ref()
            .and_then(|data| {
                let channel = data.channels.iter().find(|c| c.id == channel_id)?;
                let member = data.members_by_channel.get(&channel_id)?;
                let crt = mattermost::is_crt_enabled(&data.preferences);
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
            let cache = self.chat_caches.entry(channel_id.clone()).or_default();
            if is_unread && cache.initial_last_viewed_at == 0 && last_viewed_at > 0 {
                cache.initial_last_viewed_at = last_viewed_at;
            }
        }

        // Optimistically clear unread/mention badges in the sidebar.
        if let Some(data) = self.sidebar_data.as_mut()
            && let Some(channel) = data.channels.iter().find(|c| c.id == channel_id)
        {
            let total = channel.total_msg_count;
            let total_root = channel.total_msg_count_root;
            if let Some(member) = data.members_by_channel.get_mut(&channel_id) {
                member.msg_count = total;
                member.msg_count_root = total_root;
                member.mention_count = 0;
                member.mention_count_root = 0;
                member.urgent_mention_count = 0;
            }
        }

        self.rebuild_active_timeline(false, cx);
        self.load_channel_posts(channel_id.clone(), None, true, cx);

        if let Some(session) = self.session.clone() {
            cx.background_executor()
                .spawn(async move {
                    let _ = mattermost::mark_channel_viewed(
                        &session,
                        &channel_id,
                        prev_channel_id.as_deref(),
                    );
                })
                .detach();
        }
        cx.notify();
    }

    fn load_channel_posts(
        &mut self,
        channel_id: String,
        before_post_id: Option<String>,
        include_stats: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };

        let is_older_page = before_post_id.is_some();
        {
            let cache = self.chat_caches.entry(channel_id.clone()).or_default();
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

        let known_user_ids: HashSet<String> = self.users_by_id.keys().cloned().collect();
        let gm_usernames_to_resolve: Vec<String> = self
            .sidebar_data
            .as_ref()
            .and_then(|data| data.channels.iter().find(|c| c.id == channel_id))
            .filter(|c| c.channel_type == "G")
            .map(|c| {
                let known_usernames: HashSet<&str> = self
                    .users_by_id
                    .values()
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
                    mattermost::fetch_channel_posts(
                        &session,
                        &ch_id,
                        before_post_id.as_deref(),
                        60,
                        &known_user_ids,
                        &gm_usernames_to_resolve,
                        include_stats,
                    )
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(mut payload) => {
                        let users = std::mem::take(&mut payload.users);
                        this.merge_users(users);
                        let cache = this.chat_caches.entry(channel_id.clone()).or_default();
                        if is_older_page {
                            cache.is_loading_older = false;
                        } else {
                            cache.is_loading = false;
                        }
                        chat::merge_posts_into_cache(cache, payload, is_older_page);
                    }
                    Err(err) => {
                        let cache = this.chat_caches.entry(channel_id.clone()).or_default();
                        if is_older_page {
                            cache.is_loading_older = false;
                        } else {
                            cache.is_loading = false;
                        }
                        cache.error = Some(err.into());
                    }
                }

                if this.selected_channel_id.as_deref() == Some(channel_id.as_str()) {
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
        let Some(cache) = self.chat_caches.get(&channel_id) else {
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

    pub(crate) fn open_thread(&mut self, root_post_id: String, cx: &mut Context<Self>) {
        let Some(channel_id) = self.selected_channel_id.clone() else {
            return;
        };
        let Some(session) = self.session.clone() else {
            return;
        };

        let mut initial_posts = HashMap::new();
        let mut initial_order = Vec::new();
        if let Some(cache) = self.chat_caches.get(&channel_id)
            && let Some(root) = cache.posts_by_id.get(&root_post_id)
        {
            initial_posts.insert(root.id.clone(), root.clone());
            initial_order.push(root.id.clone());
        }

        self.active_thread = Some(chat::ActiveThreadState {
            channel_id: channel_id.clone(),
            root_post_id: root_post_id.clone(),
            posts_by_id: initial_posts,
            chronological_ids: initial_order,
            is_loading: true,
            error: None,
        });
        cx.notify();

        let known_user_ids: HashSet<String> = self.users_by_id.keys().cloned().collect();
        cx.spawn(async move |this, cx| {
            let root_id = root_post_id.clone();
            let result =
                cx.background_executor()
                    .spawn(async move {
                        mattermost::fetch_post_thread(&session, &root_id, &known_user_ids)
                    })
                    .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(mut payload) => {
                        let users = std::mem::take(&mut payload.users);
                        this.merge_users(users);
                        if let Some(thread) = this.active_thread.as_mut()
                            && thread.root_post_id == root_post_id
                        {
                            thread.is_loading = false;
                            thread.error = None;
                            thread.posts_by_id = payload.post_list.posts;
                            let mut ids: Vec<String> = thread.posts_by_id.keys().cloned().collect();
                            ids.sort_by(|a, b| {
                                let pa = &thread.posts_by_id[a];
                                let pb = &thread.posts_by_id[b];
                                pa.create_at.cmp(&pb.create_at).then_with(|| a.cmp(b))
                            });
                            thread.chronological_ids = ids;
                        }
                    }
                    Err(err) => {
                        if let Some(thread) = this.active_thread.as_mut()
                            && thread.root_post_id == root_post_id
                        {
                            thread.is_loading = false;
                            thread.error = Some(err.into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn close_thread(&mut self, cx: &mut Context<Self>) {
        self.active_thread = None;
        cx.notify();
    }

    pub(crate) fn scroll_chat_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.message_scroller
            .update(cx, |s, cx| s.scroll_to_end(cx));
    }

    pub(crate) fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session = None;
        self.error_message = None;
        self.teams.clear();
        self.active_team_id = None;
        self.preferences.clear();
        self.sidebar_data = None;
        self.sidebar_loading = false;
        self.sidebar_error = None;
        self.selected_channel_id = None;
        self.chat_caches.clear();
        self.users_by_id.clear();
        self.active_timeline = Arc::new(Vec::new());
        self.message_scroller.update(cx, |s, cx| s.reset(0, cx));
        self.active_thread = None;
        self.filter_query.clear();
        self.unread_only = false;
        self.filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.password_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        window.resize(size(px(520.0), px(580.0)));
        cx.notify();
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().secondary_hover;
        let danger_bg = cx.theme().danger;
        let danger_fg = cx.theme().danger_foreground;

        TitleBar::new().window_controls(false).child(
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
                    .child(Label::new("Mattermost Sign In").text_xl().font_semibold())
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
                                    .label(if self.password_visible {
                                        "Hide"
                                    } else {
                                        "Show"
                                    })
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
                    .disabled(self.is_loading)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_login(window, cx))),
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
            .map(|this| match &self.session {
                Some(session) => {
                    let session = session.clone();
                    this.child(sidebar::render_workspace(self, &session, cx))
                }
                None => this.child(
                    div()
                        .v_flex()
                        .flex_1()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .p_6()
                        .child(self.render_login(cx)),
                ),
            })
    }
}

fn main() {
    application().with_assets(assets::AllAssets).run(|cx| {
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
