use super::client::{
    ServerSession, build_profile_image_multipart_body, multipart_boundary,
    percent_encode_path_segment,
};
use super::error::MattermostError;
use super::models::{
    CustomStatus, MattermostUser, PatchUserNotifyPropsRequest, PatchUserTimezoneRequest,
    Preference, RevokeSessionRequest, StatusOkResponse, UpdatePasswordRequest,
    UpdateUserActiveRequest, UpdateUserProfileRequest, UpdateUserStatusRequest, UserAudit,
    UserSession, UserStatus, UserTimezone, merge_notify_props,
};

#[derive(Clone, Copy)]
pub struct MeScope<'a>(pub(crate) &'a ServerSession);

impl<'a> MeScope<'a> {
    fn user_id(self) -> &'a str {
        self.0.user_id()
    }

    fn encoded_user_id(self) -> String {
        percent_encode_path_segment(self.user_id())
    }

    pub fn fetch(self) -> Result<MattermostUser, MattermostError> {
        self.0.get_json("/api/v4/users/me")
    }

    pub fn preferences(self) -> Result<Vec<Preference>, MattermostError> {
        self.0.get_json("/api/v4/users/me/preferences")
    }

    pub fn save_preferences(self, preferences: &[Preference]) -> Result<(), MattermostError> {
        if preferences.is_empty() {
            return Ok(());
        }
        let _: serde_json::Value = self
            .0
            .put_json("/api/v4/users/me/preferences", &preferences)?;
        Ok(())
    }

    pub fn patch_timezone(
        self,
        timezone: &UserTimezone,
    ) -> Result<MattermostUser, MattermostError> {
        let body = PatchUserTimezoneRequest {
            timezone: timezone.clone(),
        };
        self.0.put_json("/api/v4/users/me/patch", &body)
    }

    /// Safely updates `notify_props` via read-modify-write so unknown/plugin keys are preserved.
    pub fn patch_notify_props(
        self,
        updates: &[(String, String)],
    ) -> Result<MattermostUser, MattermostError> {
        let fresh_user = self.fetch()?;
        let merged = merge_notify_props(&fresh_user.notify_props, updates);
        let body = PatchUserNotifyPropsRequest {
            notify_props: merged,
        };
        self.0.put_json("/api/v4/users/me/patch", &body)
    }

    pub fn update_profile(
        self,
        patch: &UpdateUserProfileRequest,
    ) -> Result<MattermostUser, MattermostError> {
        self.0.put_json("/api/v4/users/me/patch", patch)
    }

    pub fn upload_profile_image(self, filename: &str, bytes: &[u8]) -> Result<(), MattermostError> {
        if bytes.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Selected image file is empty.".to_string(),
            ));
        }
        let boundary = multipart_boundary("----MattermostProfileImageBoundary");
        let body = build_profile_image_multipart_body(&boundary, filename, bytes);
        let path = format!("/api/v4/users/{}/image", self.encoded_user_id());
        let _: serde_json::Value = self.0.post_multipart_json(&path, &boundary, body)?;
        Ok(())
    }

    pub fn delete_profile_image(self) -> Result<(), MattermostError> {
        let path = format!("/api/v4/users/{}/image", self.encoded_user_id());
        let _: serde_json::Value = self.0.delete_json(&path)?;
        Ok(())
    }

    pub fn update_password(self, request: &UpdatePasswordRequest) -> Result<(), MattermostError> {
        if request.new_password.is_empty() {
            return Err(MattermostError::InvalidInput(
                "New password is required.".to_string(),
            ));
        }
        let path = format!("/api/v4/users/{}/password", self.encoded_user_id());
        let _: serde_json::Value = self.0.put_json(&path, request)?;
        Ok(())
    }

    pub fn sessions(self) -> Result<Vec<UserSession>, MattermostError> {
        let path = format!("/api/v4/users/{}/sessions", self.encoded_user_id());
        self.0.get_json(&path)
    }

    pub fn revoke_session(self, session_id: &str) -> Result<(), MattermostError> {
        let trimmed_session_id = session_id.trim();
        if trimmed_session_id.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Session ID is required to revoke a session.".to_string(),
            ));
        }
        let path = format!("/api/v4/users/{}/sessions/revoke", self.encoded_user_id());
        let _: serde_json::Value = self.0.post_json(
            &path,
            &RevokeSessionRequest {
                session_id: trimmed_session_id.to_string(),
            },
        )?;
        Ok(())
    }

    pub fn audits(self) -> Result<Vec<UserAudit>, MattermostError> {
        let path = format!("/api/v4/users/{}/audits", self.encoded_user_id());
        self.0.get_json(&path)
    }

    pub fn update_presence(
        self,
        status: &str,
        dnd_end_time: Option<i64>,
    ) -> Result<UserStatus, MattermostError> {
        let path = format!("/api/v4/users/{}/status", self.encoded_user_id());
        let body = UpdateUserStatusRequest::new(self.user_id(), status, dnd_end_time);
        self.0.put_json(&path, &body)
    }

    pub fn update_custom_status(self, status: &CustomStatus) -> Result<(), MattermostError> {
        let path = format!("/api/v4/users/{}/status/custom", self.encoded_user_id());
        let resp: StatusOkResponse = self.0.put_json(&path, status)?;
        let _ = resp.status;
        Ok(())
    }

    pub fn unset_custom_status(self) -> Result<(), MattermostError> {
        let path = format!("/api/v4/users/{}/status/custom", self.encoded_user_id());
        let resp: StatusOkResponse = self.0.delete_json(&path)?;
        let _ = resp.status;
        Ok(())
    }

    pub fn remove_recent_custom_status(self, status: &CustomStatus) -> Result<(), MattermostError> {
        let path = format!(
            "/api/v4/users/{}/status/custom/recent/delete",
            self.encoded_user_id()
        );
        let resp: StatusOkResponse = self.0.post_json(&path, status)?;
        let _ = resp.status;
        Ok(())
    }

    /// Runs the sequential account-deactivation contract:
    /// 1. Deactivate the user (`active = false`); abort on failure without revoking sessions.
    /// 2. Revoke all sessions; tolerate failure because step 1 may already invalidate the token.
    pub fn deactivate_account(self) -> Result<(), MattermostError> {
        let active_path = format!("/api/v4/users/{}/active", self.user_id());
        let _: serde_json::Value = self
            .0
            .put_json(&active_path, &UpdateUserActiveRequest { active: false })?;

        let revoke_path = format!("/api/v4/users/{}/sessions/revoke/all", self.user_id());
        let _: Result<serde_json::Value, MattermostError> =
            self.0.post_json(&revoke_path, &serde_json::json!({}));
        Ok(())
    }

    pub fn logout(self) -> Result<(), MattermostError> {
        let resp: StatusOkResponse = self
            .0
            .post_json("/api/v4/users/logout", &serde_json::json!({}))?;
        let _ = resp.status;
        Ok(())
    }
}
