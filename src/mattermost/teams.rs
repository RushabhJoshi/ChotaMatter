use std::collections::{HashMap, HashSet};

use super::client::ServerSession;
use super::error::MattermostError;
use super::models::{
    Channel, ChannelMember, MattermostUser, OrderedSidebarCategories, Preference, SidebarCategory,
    Team, TeamSidebarData, TeamUnread, get_user_id_from_channel_name,
};
use super::sidebar::synthesize_default_categories;

#[derive(Clone, Copy)]
pub struct TeamsScope<'a>(pub(crate) &'a ServerSession);

impl<'a> TeamsScope<'a> {
    pub fn list(self) -> Result<Vec<Team>, MattermostError> {
        let teams: Vec<Team> = self.0.get_json("/api/v4/users/me/teams")?;
        Ok(teams.into_iter().filter(|t| t.delete_at == 0).collect())
    }

    pub fn unreads(self) -> Result<Vec<TeamUnread>, MattermostError> {
        self.0.get_json("/api/v4/users/me/teams/unread")
    }

    pub fn sidebar(
        self,
        team_id: &str,
        preferences: &[Preference],
        current_user: Option<&MattermostUser>,
    ) -> Result<TeamSidebarData, MattermostError> {
        let channels_path =
            format!("/api/v4/users/me/teams/{team_id}/channels?include_deleted=false");
        let channels: Vec<Channel> = self.0.get_json(&channels_path)?;

        let members_path = format!("/api/v4/users/me/teams/{team_id}/channels/members");
        let members: Vec<ChannelMember> = self.0.get_json(&members_path).unwrap_or_default();
        let members_by_channel: HashMap<String, ChannelMember> = members
            .into_iter()
            .map(|m| (m.channel_id.clone(), m))
            .collect();

        let my_id = self.0.user_id();
        let categories_path = format!("/api/v4/users/me/teams/{team_id}/channels/categories");
        let categories: OrderedSidebarCategories =
            self.0.get_json(&categories_path).unwrap_or_else(|_| {
                synthesize_default_categories(my_id, team_id, &channels, preferences)
            });

        let mut user_ids_set: HashSet<String> = HashSet::new();
        for ch in &channels {
            if ch.channel_type == "D"
                && let Some(teammate_id) = get_user_id_from_channel_name(my_id, &ch.name)
            {
                user_ids_set.insert(teammate_id);
            }
        }

        let mut users_by_id: HashMap<String, MattermostUser> = HashMap::new();
        if let Some(user) = current_user {
            users_by_id.insert(user.id.clone(), user.clone());
        }

        let fetch_ids: Vec<String> = user_ids_set
            .iter()
            .filter(|id| id.as_str() != my_id)
            .cloned()
            .collect();

        if let Ok(profiles) = self.0.users().by_ids(&fetch_ids) {
            users_by_id.extend(profiles);
        }

        let mut status_ids: Vec<String> = user_ids_set.into_iter().collect();
        if !status_ids.iter().any(|id| id == my_id) {
            status_ids.push(my_id.to_string());
        }

        let statuses_by_user_id: HashMap<String, String> = self
            .0
            .users()
            .statuses(&status_ids)
            .unwrap_or_default()
            .into_iter()
            .map(|st| (st.user_id, st.status))
            .collect();

        Ok(TeamSidebarData {
            team_id: team_id.to_string(),
            channels,
            members_by_channel,
            categories,
            users_by_id,
            statuses_by_user_id,
            preferences: preferences.to_vec(),
        })
    }

    pub fn update_sidebar_category(
        self,
        team_id: &str,
        category: &SidebarCategory,
    ) -> Result<SidebarCategory, MattermostError> {
        let path = format!(
            "/api/v4/users/me/teams/{team_id}/channels/categories/{}",
            category.id
        );
        self.0.put_json(&path, category)
    }
}
