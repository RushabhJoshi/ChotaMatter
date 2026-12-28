use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::client::{ServerSession, percent_encode_path_segment, validate_path_segment};
use super::error::MattermostError;
use super::models::{
    ChannelPostsPayload, ChannelUnreadAt, CreatePostRequest, MattermostUser, Post, PostList,
    PostSearchPayload, PostSearchRequest, Preference, Reaction,
};

pub const FLAGGED_POSTS_PER_PAGE: usize = 60;

#[derive(Serialize)]
struct AddReactionRequest<'a> {
    user_id: &'a str,
    post_id: &'a str,
    emoji_name: &'a str,
}

#[derive(Serialize)]
struct PostReminderRequest {
    target_time: i64,
}

pub(crate) fn hydrate_post_list_users(
    session: &ServerSession,
    post_list: &PostList,
    known_user_ids: &HashSet<String>,
) -> HashMap<String, MattermostUser> {
    let mut users = HashMap::new();

    for post in post_list.posts.values() {
        for participant in &post.participants {
            if !participant.id.is_empty() {
                users.insert(participant.id.clone(), participant.clone());
            }
        }
    }

    let missing_ids: Vec<String> = post_list
        .posts
        .values()
        .map(|p| p.user_id.as_str())
        .filter(|id| !id.is_empty() && !known_user_ids.contains(*id) && !users.contains_key(*id))
        .map(str::to_string)
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();

    if !missing_ids.is_empty()
        && let Ok(fetched) = session.users().by_ids(&missing_ids)
    {
        users.extend(fetched);
    }

    users
}

#[derive(Clone, Copy)]
pub struct PostsScope<'a>(pub(crate) &'a ServerSession);

impl<'a> PostsScope<'a> {
    pub fn get(self, post_id: &str) -> Result<Post, MattermostError> {
        validate_path_segment("post_id", post_id)?;
        self.0.get_json(&format!("/api/v4/posts/{post_id}"))
    }

    pub fn create(self, request: &CreatePostRequest) -> Result<Post, MattermostError> {
        self.0.post_json("/api/v4/posts", request)
    }

    pub fn thread(
        self,
        root_post_id: &str,
        known_user_ids: &HashSet<String>,
    ) -> Result<ChannelPostsPayload, MattermostError> {
        let path = format!("/api/v4/posts/{root_post_id}/thread?perPage=100");
        let post_list: PostList = self.0.get_json(&path)?;
        let users = hydrate_post_list_users(self.0, &post_list, known_user_ids);
        Ok(ChannelPostsPayload {
            post_list,
            users,
            stats: None,
        })
    }

    pub fn mark_thread_read(
        self,
        team_id: &str,
        thread_id: &str,
        timestamp_ms: i64,
    ) -> Result<(), MattermostError> {
        validate_path_segment("team_id", team_id)?;
        validate_path_segment("thread_id", thread_id)?;
        let path =
            format!("/api/v4/users/me/teams/{team_id}/threads/{thread_id}/read/{timestamp_ms}");
        let _: serde_json::Value = self.0.put_json(&path, &serde_json::json!({}))?;
        Ok(())
    }

    pub fn search(
        self,
        team_id: Option<&str>,
        request: &PostSearchRequest,
        known_user_ids: &HashSet<String>,
    ) -> Result<PostSearchPayload, MattermostError> {
        if request.terms.trim().is_empty() {
            return Err(MattermostError::InvalidInput(
                "Enter a search query or filter.".to_string(),
            ));
        }

        let path = match team_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(tid) => format!("/api/v4/teams/{tid}/posts/search"),
            None => "/api/v4/posts/search".to_string(),
        };

        let post_list: PostList = self.0.post_json(&path, request)?;
        let users = hydrate_post_list_users(self.0, &post_list, known_user_ids);
        Ok(PostSearchPayload { post_list, users })
    }

    pub fn saved(
        self,
        known_user_ids: &HashSet<String>,
    ) -> Result<PostSearchPayload, MattermostError> {
        let path = format!(
            "/api/v4/users/{}/posts/flagged?page=0&per_page={FLAGGED_POSTS_PER_PAGE}",
            self.0.user_id()
        );
        let post_list: PostList = self.0.get_json(&path)?;
        let users = hydrate_post_list_users(self.0, &post_list, known_user_ids);
        Ok(PostSearchPayload { post_list, users })
    }

    pub fn add_reaction(
        self,
        post_id: &str,
        emoji_name: &str,
    ) -> Result<Reaction, MattermostError> {
        let body = AddReactionRequest {
            user_id: self.0.user_id(),
            post_id,
            emoji_name,
        };
        self.0.post_json("/api/v4/reactions", &body)
    }

    pub fn remove_reaction(self, post_id: &str, emoji_name: &str) -> Result<(), MattermostError> {
        let encoded_emoji = percent_encode_path_segment(emoji_name);
        let path = format!("/api/v4/users/me/posts/{post_id}/reactions/{encoded_emoji}");
        let _: serde_json::Value = self.0.delete_json(&path)?;
        Ok(())
    }

    pub fn save(self, post_id: &str) -> Result<(), MattermostError> {
        let body = vec![Preference::flagged_post(self.0.user_id(), post_id)];
        let _: serde_json::Value = self.0.put_json("/api/v4/users/me/preferences", &body)?;
        Ok(())
    }

    pub fn unsave(self, post_id: &str) -> Result<(), MattermostError> {
        let body = vec![Preference::flagged_post(self.0.user_id(), post_id)];
        let _: serde_json::Value = self
            .0
            .post_json("/api/v4/users/me/preferences/delete", &body)?;
        Ok(())
    }

    pub fn pin(self, post_id: &str) -> Result<(), MattermostError> {
        let path = format!("/api/v4/posts/{post_id}/pin");
        let _: serde_json::Value = self.0.post_json(&path, &serde_json::json!({}))?;
        Ok(())
    }

    pub fn unpin(self, post_id: &str) -> Result<(), MattermostError> {
        let path = format!("/api/v4/posts/{post_id}/unpin");
        let _: serde_json::Value = self.0.post_json(&path, &serde_json::json!({}))?;
        Ok(())
    }

    pub fn mark_unread(self, post_id: &str) -> Result<ChannelUnreadAt, MattermostError> {
        let path = format!("/api/v4/users/me/posts/{post_id}/set_unread");
        self.0.post_json(&path, &serde_json::json!({}))
    }

    pub fn set_reminder(self, post_id: &str, target_time_secs: i64) -> Result<(), MattermostError> {
        let path = format!("/api/v4/users/me/posts/{post_id}/reminder");
        let body = PostReminderRequest {
            target_time: target_time_secs,
        };
        let _: serde_json::Value = self.0.post_json(&path, &body)?;
        Ok(())
    }
}
