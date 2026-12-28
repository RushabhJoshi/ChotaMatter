use std::collections::HashSet;

use serde::Serialize;

use super::client::{ServerSession, validate_path_segment};
use super::error::MattermostError;
use super::models::{Channel, ChannelPostsPayload, ChannelStats, PostList};
use super::posts::hydrate_post_list_users;

#[derive(Debug, Clone)]
pub struct ChannelPostsQuery<'a> {
    pub channel_id: &'a str,
    pub before_post_id: Option<&'a str>,
    pub per_page: usize,
    pub known_user_ids: &'a HashSet<String>,
    pub gm_usernames_to_resolve: &'a [String],
    pub include_stats: bool,
}

impl<'a> ChannelPostsQuery<'a> {
    pub fn new(channel_id: &'a str, known_user_ids: &'a HashSet<String>) -> Self {
        Self {
            channel_id,
            before_post_id: None,
            per_page: 60,
            known_user_ids,
            gm_usernames_to_resolve: &[],
            include_stats: false,
        }
    }

    pub fn before(mut self, post_id: Option<&'a str>) -> Self {
        self.before_post_id = post_id;
        self
    }

    pub fn per_page(mut self, per_page: usize) -> Self {
        self.per_page = per_page;
        self
    }

    pub fn resolve_gm_usernames(mut self, usernames: &'a [String]) -> Self {
        self.gm_usernames_to_resolve = usernames;
        self
    }

    pub fn with_stats(mut self, include_stats: bool) -> Self {
        self.include_stats = include_stats;
        self
    }
}

#[derive(Serialize)]
struct ViewChannelRequest<'a> {
    channel_id: &'a str,
    prev_channel_id: &'a str,
}

#[derive(Clone, Copy)]
pub struct ChannelsScope<'a>(pub(crate) &'a ServerSession);

impl<'a> ChannelsScope<'a> {
    pub fn get(self, channel_id: &str) -> Result<Channel, MattermostError> {
        self.0.get_json(&format!("/api/v4/channels/{channel_id}"))
    }

    pub fn by_name_for_team(
        self,
        team_id: &str,
        channel_name: &str,
    ) -> Result<Channel, MattermostError> {
        validate_path_segment("team_id", team_id)?;
        validate_path_segment("channel_name", channel_name)?;
        self.0.get_json(&format!(
            "/api/v4/teams/{team_id}/channels/name/{channel_name}"
        ))
    }

    pub fn direct(self, other_user_id: &str) -> Result<Channel, MattermostError> {
        let pair = [self.0.user_id(), other_user_id];
        self.0.post_json("/api/v4/channels/direct", &pair)
    }

    pub fn stats(self, channel_id: &str) -> Result<ChannelStats, MattermostError> {
        self.0
            .get_json(&format!("/api/v4/channels/{channel_id}/stats"))
    }

    pub fn posts(
        self,
        query: &ChannelPostsQuery<'_>,
    ) -> Result<ChannelPostsPayload, MattermostError> {
        let mut path = format!(
            "/api/v4/channels/{}/posts?per_page={}",
            query.channel_id, query.per_page
        );
        if let Some(before_id) = query.before_post_id.filter(|id| !id.is_empty()) {
            path.push_str(&format!("&before={before_id}"));
        }

        let post_list: PostList = self.0.get_json(&path)?;
        let mut users = hydrate_post_list_users(self.0, &post_list, query.known_user_ids);

        if !query.gm_usernames_to_resolve.is_empty()
            && let Ok(gm_users) = self.0.users().by_usernames(query.gm_usernames_to_resolve)
        {
            users.extend(gm_users);
        }

        let stats = if query.include_stats {
            self.stats(query.channel_id).ok()
        } else {
            None
        };

        Ok(ChannelPostsPayload {
            post_list,
            users,
            stats,
        })
    }

    pub fn mark_viewed(
        self,
        channel_id: &str,
        prev_channel_id: Option<&str>,
    ) -> Result<(), MattermostError> {
        let body = ViewChannelRequest {
            channel_id,
            prev_channel_id: prev_channel_id.unwrap_or(""),
        };
        let _: serde_json::Value = self
            .0
            .post_json("/api/v4/channels/members/me/view", &body)?;
        Ok(())
    }
}
