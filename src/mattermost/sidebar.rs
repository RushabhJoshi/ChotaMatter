use std::collections::{HashMap, HashSet};

use super::models::{
    Channel, ChannelMember, MattermostUser, OrderedSidebarCategories, Post, Preference,
    ServerClientConfig, SidebarCategory, SidebarChannelItem, SidebarChannelKind, SidebarSection,
    TeamSidebarData, find_preference, get_user_id_from_channel_name, is_crt_enabled,
    teammate_name_display, visible_dm_limit,
};

pub(crate) fn synthesize_default_categories(
    user_id: &str,
    team_id: &str,
    channels: &[Channel],
    preferences: &[Preference],
) -> OrderedSidebarCategories {
    let favorite_ids: HashSet<&str> = preferences
        .iter()
        .filter(|p| p.category == "favorite_channel" && p.value == "true")
        .map(|p| p.name.as_str())
        .collect();

    let mut fav_ids = Vec::new();
    let mut ch_ids = Vec::new();
    let mut dm_ids = Vec::new();

    for ch in channels {
        if ch.delete_at != 0 {
            continue;
        }
        if favorite_ids.contains(ch.id.as_str()) {
            fav_ids.push(ch.id.clone());
        } else if ch.channel_type == "D" || ch.channel_type == "G" {
            dm_ids.push(ch.id.clone());
        } else {
            ch_ids.push(ch.id.clone());
        }
    }

    let fav_id = format!("local_favorites_{team_id}");
    let ch_id = format!("local_channels_{team_id}");
    let dm_id = format!("local_direct_messages_{team_id}");

    OrderedSidebarCategories {
        order: vec![fav_id.clone(), ch_id.clone(), dm_id.clone()],
        categories: vec![
            SidebarCategory {
                id: fav_id,
                user_id: user_id.to_string(),
                team_id: team_id.to_string(),
                sort_order: 0,
                sorting: String::new(),
                category_type: "favorites".to_string(),
                display_name: "Favorites".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: fav_ids,
            },
            SidebarCategory {
                id: ch_id,
                user_id: user_id.to_string(),
                team_id: team_id.to_string(),
                sort_order: 10,
                sorting: String::new(),
                category_type: "channels".to_string(),
                display_name: "Channels".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: ch_ids,
            },
            SidebarCategory {
                id: dm_id,
                user_id: user_id.to_string(),
                team_id: team_id.to_string(),
                sort_order: 20,
                sorting: "recent".to_string(),
                category_type: "direct_messages".to_string(),
                display_name: "Direct Messages".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: dm_ids,
            },
        ],
    }
}

/// Optimistically clears local unread, mention, and urgent mention counts for the given channels.
pub fn mark_channels_read_optimistically(data: &mut TeamSidebarData, channel_ids: &[String]) {
    for channel_id in channel_ids {
        let Some(channel) = data.channels.iter().find(|c| &c.id == channel_id) else {
            continue;
        };
        let total = channel.total_msg_count;
        let total_root = channel.total_msg_count_root;
        if let Some(member) = data.members_by_channel.get_mut(channel_id) {
            member.msg_count = total;
            member.msg_count_root = total_root;
            member.mention_count = 0;
            member.mention_count_root = 0;
            member.urgent_mention_count = 0;
        }
    }
}

/// Updates local channel and member message/mention counts when a WebSocket `posted` event arrives.
pub fn apply_posted_to_sidebar(
    data: &mut TeamSidebarData,
    current_user_id: &str,
    post: &Post,
    mentions: &[String],
    is_active_channel: bool,
    is_active_thread: bool,
    crt_enabled: bool,
) -> bool {
    let Some(channel) = data.channels.iter_mut().find(|c| c.id == post.channel_id) else {
        return false;
    };

    let is_root = post.root_id.is_empty();
    channel.total_msg_count += 1;
    channel.last_post_at = channel.last_post_at.max(post.create_at);
    if is_root {
        channel.total_msg_count_root += 1;
        channel.last_root_post_at = channel.last_root_post_at.max(post.create_at);
    }

    let total = channel.total_msg_count;
    let total_root = channel.total_msg_count_root;

    if let Some(member) = data.members_by_channel.get_mut(&post.channel_id) {
        let is_own_post = post.user_id == current_user_id;
        let is_viewed_here =
            is_own_post || (is_active_channel && (!crt_enabled || is_root || is_active_thread));
        if is_viewed_here {
            member.msg_count = total;
            if is_root {
                member.msg_count_root = total_root;
            }
        } else if mentions.iter().any(|id| id == current_user_id) {
            member.mention_count += 1;
            if is_root {
                member.mention_count_root += 1;
            }
        }
    }

    true
}

pub fn resolve_group_unread_channels(
    preferences: &[Preference],
    config: &ServerClientConfig,
) -> bool {
    if let Some(value) = find_preference(preferences, "sidebar_settings", "show_unread_section") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed == "true";
        }
    }

    if let Some(legacy_raw) = find_preference(preferences, "sidebar_settings", "") {
        let trimmed = legacy_raw.trim();
        if !trimmed.is_empty()
            && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(unreads_at_top) = parsed.get("unreads_at_top").and_then(|v| v.as_str())
        {
            return unreads_at_top == "true";
        }
    }

    config
        .experimental_group_unread_channels
        .trim()
        .eq_ignore_ascii_case("default_on")
}

pub(crate) fn calculate_unread(
    channel: &Channel,
    member: Option<&ChannelMember>,
    crt_enabled: bool,
    category_muted: bool,
) -> (bool, i64, bool, bool) {
    let Some(member) = member else {
        return (false, 0, false, category_muted);
    };

    let is_muted = category_muted || member.notify_props.mark_unread == "mention";
    let (messages, mentions) = if crt_enabled {
        (
            (channel.total_msg_count_root - member.msg_count_root).max(0),
            member.mention_count_root.max(0),
        )
    } else {
        (
            (channel.total_msg_count - member.msg_count).max(0),
            member.mention_count.max(0),
        )
    };
    let has_urgent = member.urgent_mention_count > 0;
    let is_unread = mentions > 0 || (!is_muted && messages > 0);

    (is_unread, mentions, has_urgent, is_muted)
}

fn resolve_channel_display(
    channel: &Channel,
    current_user: &MattermostUser,
    data: &TeamSidebarData,
    name_format: &str,
) -> (String, SidebarChannelKind) {
    match channel.channel_type.as_str() {
        "P" => {
            let name = if !channel.display_name.trim().is_empty() {
                channel.display_name.clone()
            } else {
                channel.name.clone()
            };
            (name, SidebarChannelKind::Private)
        }
        "D" => {
            let teammate_id = get_user_id_from_channel_name(&current_user.id, &channel.name)
                .unwrap_or_else(|| current_user.id.clone());
            let is_self = teammate_id == current_user.id;
            let teammate = data.users_by_id.get(&teammate_id);
            let base_name = teammate
                .map(|u| u.formatted_name(name_format))
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    if !channel.display_name.trim().is_empty() {
                        Some(channel.display_name.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| teammate_id.clone());

            let display_name = if is_self {
                format!("{base_name} (you)")
            } else {
                base_name
            };

            let status = data
                .statuses_by_user_id
                .get(&teammate_id)
                .cloned()
                .unwrap_or_else(|| "offline".to_string());
            let initials = teammate
                .map(MattermostUser::initials)
                .filter(|i| !i.is_empty())
                .unwrap_or_else(|| "DM".to_string());

            (
                display_name,
                SidebarChannelKind::Direct {
                    teammate_id,
                    status,
                    is_self,
                    initials,
                },
            )
        }
        "G" => {
            let parts: Vec<&str> = channel
                .display_name
                .split(", ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let member_count = parts.len().max(2);
            let mut names: Vec<String> = parts
                .into_iter()
                .filter(|username| *username != current_user.username)
                .map(|username| {
                    data.users_by_id
                        .values()
                        .find(|u| u.username == username)
                        .map(|u| u.formatted_name(name_format))
                        .unwrap_or_else(|| username.to_string())
                })
                .collect();
            names.sort_by_key(|a| a.to_lowercase());
            let display_name = if names.is_empty() {
                if !channel.display_name.trim().is_empty() {
                    channel.display_name.clone()
                } else {
                    "Group Message".to_string()
                }
            } else {
                names.join(", ")
            };
            (display_name, SidebarChannelKind::Group { member_count })
        }
        _ => {
            let name = if !channel.display_name.trim().is_empty() {
                channel.display_name.clone()
            } else {
                channel.name.clone()
            };
            (name, SidebarChannelKind::Public)
        }
    }
}

fn default_section_title(category: &SidebarCategory) -> String {
    if !category.display_name.trim().is_empty() {
        return category.display_name.clone();
    }
    match category.category_type.as_str() {
        "favorites" => "Favorites".to_string(),
        "channels" => "Channels".to_string(),
        "direct_messages" => "Direct Messages".to_string(),
        _ => "Category".to_string(),
    }
}

fn dm_last_viewed_at(
    channel_id: &str,
    member: Option<&ChannelMember>,
    preferences: &[Preference],
) -> i64 {
    let member_ts = member.map(|m| m.last_viewed_at).unwrap_or(0);
    let approx_ts = find_preference(preferences, "channel_approximate_view_time", channel_id)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let open_ts = find_preference(preferences, "channel_open_time", channel_id)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    member_ts.max(approx_ts).max(open_ts)
}

#[allow(clippy::too_many_arguments)]
fn should_show_dm_or_gm(
    channel: &Channel,
    category_type: &str,
    current_user: &MattermostUser,
    data: &TeamSidebarData,
    selected_channel_id: Option<&str>,
    is_unread: bool,
    has_dm_show_prefs: bool,
    has_gm_show_prefs: bool,
) -> bool {
    if is_unread || selected_channel_id == Some(channel.id.as_str()) {
        return true;
    }

    if channel.channel_type == "D" {
        let teammate_id = get_user_id_from_channel_name(&current_user.id, &channel.name);
        if category_type == "direct_messages"
            && let Some(tid) = teammate_id.as_deref()
            && let Some(teammate) = data.users_by_id.get(tid)
        {
            let last_viewed = dm_last_viewed_at(
                &channel.id,
                data.members_by_channel.get(&channel.id),
                &data.preferences,
            );
            if teammate.delete_at > 0 && teammate.delete_at > last_viewed {
                return false;
            }
        }

        if has_dm_show_prefs && let Some(tid) = teammate_id.as_deref() {
            return matches!(
                find_preference(&data.preferences, "direct_channel_show", tid),
                Some(val) if val != "false"
            );
        }
    } else if channel.channel_type == "G" && has_gm_show_prefs {
        return matches!(
            find_preference(&data.preferences, "group_channel_show", &channel.id),
            Some(val) if val != "false"
        );
    }

    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn build_sidebar_sections(
    data: &TeamSidebarData,
    current_user: &MattermostUser,
    selected_channel_id: Option<&str>,
    filter_query: &str,
    unread_only: bool,
) -> Vec<SidebarSection> {
    let crt_enabled = is_crt_enabled(&data.preferences);
    let name_format = teammate_name_display(&data.preferences);
    build_sidebar_sections_with_display(
        data,
        current_user,
        selected_channel_id,
        filter_query,
        unread_only,
        crt_enabled,
        name_format,
    )
}

pub const UNREADS_CATEGORY_TYPE: &str = "unreads";

fn channel_activity_timestamp(channel: &Channel, crt_enabled: bool) -> i64 {
    if crt_enabled && channel.last_root_post_at > 0 {
        channel.last_root_post_at
    } else {
        channel.last_post_at
    }
    .max(channel.create_at)
}

#[derive(Clone, Copy, Debug)]
pub struct SidebarSectionOptions<'a> {
    pub selected_channel_id: Option<&'a str>,
    pub filter_query: &'a str,
    pub unread_only: bool,
    pub crt_enabled: bool,
    pub name_format: &'a str,
    pub group_unread_channels: bool,
}

pub fn build_sidebar_sections_with_display(
    data: &TeamSidebarData,
    current_user: &MattermostUser,
    selected_channel_id: Option<&str>,
    filter_query: &str,
    unread_only: bool,
    crt_enabled: bool,
    name_format: &str,
) -> Vec<SidebarSection> {
    build_sidebar_sections_with_settings(
        data,
        current_user,
        SidebarSectionOptions {
            selected_channel_id,
            filter_query,
            unread_only,
            crt_enabled,
            name_format,
            group_unread_channels: false,
        },
    )
}

pub fn build_sidebar_sections_with_settings(
    data: &TeamSidebarData,
    current_user: &MattermostUser,
    options: SidebarSectionOptions<'_>,
) -> Vec<SidebarSection> {
    let SidebarSectionOptions {
        selected_channel_id,
        filter_query,
        unread_only,
        crt_enabled,
        name_format,
        group_unread_channels,
    } = options;
    let effective_unread_only = if group_unread_channels {
        false
    } else {
        unread_only
    };
    let dm_limit = visible_dm_limit(&data.preferences);
    let query = filter_query.trim().to_lowercase();

    let has_dm_show_prefs = data
        .preferences
        .iter()
        .any(|p| p.category == "direct_channel_show");
    let has_gm_show_prefs = data
        .preferences
        .iter()
        .any(|p| p.category == "group_channel_show");

    let channels_by_id: HashMap<&str, &Channel> =
        data.channels.iter().map(|c| (c.id.as_str(), c)).collect();

    // Order categories using OrderedSidebarCategories.order, appending any remaining by sort_order.
    let by_cat_id: HashMap<&str, &SidebarCategory> = data
        .categories
        .categories
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut ordered_categories: Vec<SidebarCategory> = Vec::new();
    let mut seen_cat_ids: HashSet<String> = HashSet::new();

    for cat_id in &data.categories.order {
        if let Some(cat) = by_cat_id.get(cat_id.as_str())
            && seen_cat_ids.insert(cat.id.clone())
        {
            ordered_categories.push((*cat).clone());
        }
    }

    let mut remaining: Vec<&SidebarCategory> = data
        .categories
        .categories
        .iter()
        .filter(|c| !seen_cat_ids.contains(&c.id))
        .collect();
    remaining.sort_by_key(|c| c.sort_order);
    for cat in remaining {
        ordered_categories.push(cat.clone());
    }

    // Ensure Favorites, Channels, and Direct Messages sections always exist.
    if !ordered_categories
        .iter()
        .any(|c| c.category_type == "favorites")
    {
        ordered_categories.insert(
            0,
            SidebarCategory {
                id: format!("local_favorites_{}", data.team_id),
                user_id: current_user.id.clone(),
                team_id: data.team_id.clone(),
                sort_order: 0,
                sorting: String::new(),
                category_type: "favorites".to_string(),
                display_name: "Favorites".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: Vec::new(),
            },
        );
    }
    if !ordered_categories
        .iter()
        .any(|c| c.category_type == "channels")
    {
        ordered_categories.push(SidebarCategory {
            id: format!("local_channels_{}", data.team_id),
            user_id: current_user.id.clone(),
            team_id: data.team_id.clone(),
            sort_order: 10,
            sorting: String::new(),
            category_type: "channels".to_string(),
            display_name: "Channels".to_string(),
            muted: false,
            collapsed: false,
            channel_ids: Vec::new(),
        });
    }
    if !ordered_categories
        .iter()
        .any(|c| c.category_type == "direct_messages")
    {
        ordered_categories.push(SidebarCategory {
            id: format!("local_direct_messages_{}", data.team_id),
            user_id: current_user.id.clone(),
            team_id: data.team_id.clone(),
            sort_order: 20,
            sorting: "recent".to_string(),
            category_type: "direct_messages".to_string(),
            display_name: "Direct Messages".to_string(),
            muted: false,
            collapsed: false,
            channel_ids: Vec::new(),
        });
    }

    // Collect favorite channel IDs and track all categorized channel IDs for orphan fallback.
    let favorite_ids: HashSet<String> = ordered_categories
        .iter()
        .filter(|c| c.category_type == "favorites")
        .flat_map(|c| c.channel_ids.iter().cloned())
        .collect();

    let categorized_ids: HashSet<String> = ordered_categories
        .iter()
        .flat_map(|c| c.channel_ids.iter().cloned())
        .collect();

    let mut orphan_regular_ids: Vec<String> = Vec::new();
    let mut orphan_dm_ids: Vec<String> = Vec::new();
    for ch in &data.channels {
        if !categorized_ids.contains(&ch.id) {
            if ch.channel_type == "D" || ch.channel_type == "G" {
                orphan_dm_ids.push(ch.id.clone());
            } else {
                orphan_regular_ids.push(ch.id.clone());
            }
        }
    }

    let mut sections: Vec<SidebarSection> = ordered_categories
        .into_iter()
        .map(|mut category| {
            if category.category_type == "channels" && !orphan_regular_ids.is_empty() {
                category.channel_ids.append(&mut orphan_regular_ids);
            } else if category.category_type == "direct_messages" && !orphan_dm_ids.is_empty() {
                category.channel_ids.append(&mut orphan_dm_ids);
            }

            let mut resolved_items: Vec<SidebarChannelItem> = Vec::new();
            let mut dm_unread_count = 0usize;

            for channel_id in &category.channel_ids {
                let Some(&channel) = channels_by_id.get(channel_id.as_str()) else {
                    continue;
                };
                if channel.delete_at != 0 && selected_channel_id != Some(channel.id.as_str()) {
                    continue;
                }

                let member = data.members_by_channel.get(&channel.id);
                let (is_unread, mentions, has_urgent, is_muted) =
                    calculate_unread(channel, member, crt_enabled, category.muted);

                if (channel.channel_type == "D" || channel.channel_type == "G")
                    && !should_show_dm_or_gm(
                        channel,
                        &category.category_type,
                        current_user,
                        data,
                        selected_channel_id,
                        is_unread,
                        has_dm_show_prefs,
                        has_gm_show_prefs,
                    )
                {
                    continue;
                }

                if is_unread {
                    dm_unread_count += 1;
                }

                let (display_name, kind) =
                    resolve_channel_display(channel, current_user, data, name_format);

                resolved_items.push(SidebarChannelItem {
                    channel: channel.clone(),
                    display_name,
                    kind,
                    is_unread,
                    mentions,
                    has_urgent,
                    is_muted,
                    is_favorite: favorite_ids.contains(&channel.id),
                });
            }

            // Apply Mattermost's autoclose DM limit in the Direct Messages category.
            if category.category_type == "direct_messages" {
                let max_visible = dm_limit.max(dm_unread_count);
                if resolved_items.len() > max_visible {
                    resolved_items.sort_by(|a, b| {
                        let a_sel = selected_channel_id == Some(a.channel.id.as_str());
                        let b_sel = selected_channel_id == Some(b.channel.id.as_str());
                        b.is_unread
                            .cmp(&a.is_unread)
                            .then_with(|| b_sel.cmp(&a_sel))
                            .then_with(|| {
                                let a_lv = dm_last_viewed_at(
                                    &a.channel.id,
                                    data.members_by_channel.get(&a.channel.id),
                                    &data.preferences,
                                );
                                let b_lv = dm_last_viewed_at(
                                    &b.channel.id,
                                    data.members_by_channel.get(&b.channel.id),
                                    &data.preferences,
                                );
                                b_lv.cmp(&a_lv)
                            })
                    });
                    resolved_items.truncate(max_visible);
                }
            }

            // Sort items according to category.sorting.
            match category.sorting.as_str() {
                "recent" => {
                    resolved_items.sort_by(|a, b| {
                        let a_ts = channel_activity_timestamp(&a.channel, crt_enabled);
                        let b_ts = channel_activity_timestamp(&b.channel, crt_enabled);
                        b_ts.cmp(&a_ts)
                    });
                }
                "manual" => {
                    // Keep category.channel_ids order.
                }
                _ => {
                    // "alpha" or default: muted channels last, then alphabetical.
                    resolved_items.sort_by(|a, b| {
                        a.is_muted
                            .cmp(&b.is_muted)
                            .then_with(|| {
                                a.display_name
                                    .to_lowercase()
                                    .cmp(&b.display_name.to_lowercase())
                            })
                            .then_with(|| a.display_name.cmp(&b.display_name))
                    });
                }
            }

            // Apply search query and unread-only filter.
            if !query.is_empty() || effective_unread_only {
                resolved_items.retain(|item| {
                    if effective_unread_only && !item.is_unread {
                        return false;
                    }
                    if !query.is_empty() {
                        let matches_display = item.display_name.to_lowercase().contains(&query);
                        let matches_name = item.channel.name.to_lowercase().contains(&query);
                        if !matches_display && !matches_name {
                            return false;
                        }
                    }
                    true
                });
            }

            SidebarSection {
                category_id: category.id.clone(),
                category_type: category.category_type.clone(),
                title: default_section_title(&category),
                collapsed: category.collapsed,
                muted: category.muted,
                items: resolved_items,
            }
        })
        .collect();

    if group_unread_channels {
        let mut unread_items: Vec<SidebarChannelItem> = Vec::new();
        let mut seen_unread_ids: HashSet<String> = HashSet::new();

        for section in &mut sections {
            let mut kept = Vec::with_capacity(section.items.len());
            for item in section.items.drain(..) {
                if item.is_unread {
                    if seen_unread_ids.insert(item.channel.id.clone()) {
                        unread_items.push(item);
                    }
                } else {
                    kept.push(item);
                }
            }
            section.items = kept;
        }

        if !unread_items.is_empty() {
            unread_items.sort_by(|a, b| {
                b.has_urgent
                    .cmp(&a.has_urgent)
                    .then_with(|| (b.mentions > 0).cmp(&(a.mentions > 0)))
                    .then_with(|| {
                        channel_activity_timestamp(&b.channel, crt_enabled)
                            .cmp(&channel_activity_timestamp(&a.channel, crt_enabled))
                    })
                    .then_with(|| {
                        a.display_name
                            .to_lowercase()
                            .cmp(&b.display_name.to_lowercase())
                    })
                    .then_with(|| a.display_name.cmp(&b.display_name))
            });

            sections.insert(
                0,
                SidebarSection {
                    category_id: "unreads".to_string(),
                    category_type: UNREADS_CATEGORY_TYPE.to_string(),
                    title: "Unreads".to_string(),
                    collapsed: false,
                    muted: false,
                    items: unread_items,
                },
            );
        }
    }

    sections
}
