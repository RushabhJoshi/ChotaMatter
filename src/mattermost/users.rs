use std::collections::HashMap;

use super::client::{ServerSession, percent_encode_path_segment};
use super::error::MattermostError;
use super::models::{FetchedImage, MattermostUser, UserStatus};

#[derive(Clone, Copy)]
pub struct UsersScope<'a>(pub(crate) &'a ServerSession);

impl<'a> UsersScope<'a> {
    pub fn by_ids(
        self,
        user_ids: &[String],
    ) -> Result<HashMap<String, MattermostUser>, MattermostError> {
        let mut users = HashMap::new();
        for chunk in user_ids.chunks(200) {
            let profiles: Vec<MattermostUser> =
                self.0.post_json("/api/v4/users/ids", &chunk.to_vec())?;
            for profile in profiles {
                users.insert(profile.id.clone(), profile);
            }
        }
        Ok(users)
    }

    pub fn by_usernames(
        self,
        usernames: &[String],
    ) -> Result<HashMap<String, MattermostUser>, MattermostError> {
        let mut users = HashMap::new();
        for chunk in usernames.chunks(200) {
            let profiles: Vec<MattermostUser> = self
                .0
                .post_json("/api/v4/users/usernames", &chunk.to_vec())?;
            for profile in profiles {
                users.insert(profile.id.clone(), profile);
            }
        }
        Ok(users)
    }

    pub fn statuses(self, user_ids: &[String]) -> Result<Vec<UserStatus>, MattermostError> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut all_statuses = Vec::new();
        for chunk in user_ids.chunks(200) {
            let statuses: Vec<UserStatus> = self
                .0
                .post_json("/api/v4/users/status/ids", &chunk.to_vec())?;
            all_statuses.extend(statuses);
        }
        Ok(all_statuses)
    }

    pub fn avatar(self, user_id: &str) -> Result<FetchedImage, MattermostError> {
        let trimmed_id = user_id.trim();
        if trimmed_id.is_empty() {
            return Err(MattermostError::InvalidInput(
                "User ID is required".to_string(),
            ));
        }
        let encoded_id = percent_encode_path_segment(trimmed_id);
        let path = format!("/api/v4/users/{encoded_id}/image");
        self.0.get_image(&path, "avatar")
    }
}
