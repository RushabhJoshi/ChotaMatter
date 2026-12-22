use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    label::Label,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgba,
};

use crate::LoginApp;
use crate::icons::{icon, render_avatar_image};
use crate::mattermost::{
    MattermostUser, ServerClientConfig, UpdatePasswordRequest, UpdateUserProfileRequest, UserAudit,
    UserSession,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileTab {
    Profile,
    Security,
}

impl ProfileTab {
    pub fn header_title(self) -> &'static str {
        match self {
            Self::Profile => "Profile Settings",
            Self::Security => "Security Settings",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSection {
    FullName,
    Username,
    Nickname,
    Position,
    Email,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecuritySection {
    Password,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldLock {
    pub locked: bool,
    pub reason: Option<String>,
}

impl FieldLock {
    pub fn unlocked() -> Self {
        Self {
            locked: false,
            reason: None,
        }
    }

    pub fn locked(reason: impl Into<String>) -> Self {
        Self {
            locked: true,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileLocks {
    pub first_name: FieldLock,
    pub last_name: FieldLock,
    pub username: FieldLock,
    pub nickname: FieldLock,
    pub position: FieldLock,
    pub email: FieldLock,
    pub profile_picture: FieldLock,
}

fn is_config_true(val: &str) -> bool {
    val.trim().eq_ignore_ascii_case("true")
}

impl ProfileLocks {
    pub fn from_user_and_config(user: &MattermostUser, config: &ServerClientConfig) -> Self {
        let auth = user.auth_service.trim().to_ascii_lowercase();
        let is_ldap = auth == "ldap";
        let is_saml = auth == "saml";
        let is_external = !auth.is_empty();

        if is_ldap {
            let ldap_reason = "This field is managed by your LDAP provider.";
            Self {
                first_name: if is_config_true(&config.ldap_first_name_attribute_set) {
                    FieldLock::locked(ldap_reason)
                } else {
                    FieldLock::unlocked()
                },
                last_name: if is_config_true(&config.ldap_last_name_attribute_set) {
                    FieldLock::locked(ldap_reason)
                } else {
                    FieldLock::unlocked()
                },
                username: FieldLock::locked("Username is managed through your login provider."),
                nickname: if is_config_true(&config.ldap_nickname_attribute_set) {
                    FieldLock::locked(ldap_reason)
                } else {
                    FieldLock::unlocked()
                },
                position: if is_config_true(&config.ldap_position_attribute_set) {
                    FieldLock::locked(ldap_reason)
                } else {
                    FieldLock::unlocked()
                },
                email: FieldLock::locked("Email is managed through your login provider."),
                profile_picture: if is_config_true(&config.ldap_picture_attribute_set) {
                    FieldLock::locked("Profile picture is managed by your LDAP provider.")
                } else {
                    FieldLock::unlocked()
                },
            }
        } else if is_saml {
            let saml_reason = "This field is managed by your SAML provider.";
            Self {
                first_name: if is_config_true(&config.saml_first_name_attribute_set) {
                    FieldLock::locked(saml_reason)
                } else {
                    FieldLock::unlocked()
                },
                last_name: if is_config_true(&config.saml_last_name_attribute_set) {
                    FieldLock::locked(saml_reason)
                } else {
                    FieldLock::unlocked()
                },
                username: FieldLock::locked("Username is managed through your login provider."),
                nickname: if is_config_true(&config.saml_nickname_attribute_set) {
                    FieldLock::locked(saml_reason)
                } else {
                    FieldLock::unlocked()
                },
                position: if is_config_true(&config.saml_position_attribute_set) {
                    FieldLock::locked(saml_reason)
                } else {
                    FieldLock::unlocked()
                },
                email: FieldLock::locked("Email is managed through your login provider."),
                profile_picture: FieldLock::unlocked(),
            }
        } else if is_external {
            Self {
                email: FieldLock::locked("Email is managed through your login provider."),
                ..Default::default()
            }
        } else {
            Self::default()
        }
    }

    pub fn full_name_locked(&self) -> bool {
        self.first_name.locked && self.last_name.locked
    }

    pub fn full_name_reason(&self) -> Option<&str> {
        self.first_name
            .reason
            .as_deref()
            .or(self.last_name.reason.as_deref())
    }

    pub fn can_edit(&self, section: ProfileSection) -> bool {
        match section {
            ProfileSection::FullName => !self.full_name_locked(),
            ProfileSection::Username => !self.username.locked,
            ProfileSection::Nickname => !self.nickname.locked,
            ProfileSection::Position => !self.position.locked,
            ProfileSection::Email => !self.email.locked,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileDraft {
    pub first_name: String,
    pub last_name: String,
    pub username: String,
    pub nickname: String,
    pub position: String,
    pub email: String,
}

impl ProfileDraft {
    pub fn from_user(user: &MattermostUser) -> Self {
        Self {
            first_name: user.first_name.clone(),
            last_name: user.last_name.clone(),
            username: user.username.clone(),
            nickname: user.nickname.clone(),
            position: user.position.clone(),
            email: user.email.clone(),
        }
    }
}

pub fn validate_username(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Username is required.".to_string());
    }
    if trimmed.len() > 64 {
        return Err("Username must be 64 characters or fewer.".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(
            "Username may only contain letters, numbers, periods, hyphens, and underscores."
                .to_string(),
        );
    }
    Ok(trimmed.to_string())
}

pub fn validate_email(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Email is required.".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("Email cannot contain whitespace.".to_string());
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err("Enter a valid email address.".to_string());
    };
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || domain.contains('@') {
        return Err("Enter a valid email address.".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn validate_optional_text(raw: &str, label: &str, max_len: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max_len {
        return Err(format!("{label} must be {max_len} characters or fewer."));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone)]
pub struct PendingProfileSave {
    pub previous_user: MattermostUser,
    pub request: UpdateUserProfileRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordRules {
    pub min_length: usize,
    pub max_length: Option<usize>,
    pub require_lowercase: bool,
    pub require_uppercase: bool,
    pub require_number: bool,
    pub require_symbol: bool,
}

impl PasswordRules {
    pub fn from_config(config: &ServerClientConfig) -> Self {
        let min_length = config
            .password_minimum_length
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
            .unwrap_or(5);
        let max_length = config
            .password_maximum_length
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0);
        Self {
            min_length,
            max_length,
            require_lowercase: is_config_true(&config.password_require_lowercase),
            require_uppercase: is_config_true(&config.password_require_uppercase),
            require_number: is_config_true(&config.password_require_number),
            require_symbol: is_config_true(&config.password_require_symbol),
        }
    }

    pub fn requirements_summary(&self) -> String {
        let mut reqs = Vec::new();
        if self.require_lowercase {
            reqs.push("lowercase");
        }
        if self.require_uppercase {
            reqs.push("uppercase");
        }
        if self.require_number {
            reqs.push("number");
        }
        if self.require_symbol {
            reqs.push("symbol");
        }
        let mut base = format!("Must be at least {} characters", self.min_length);
        if let Some(max) = self.max_length {
            base.push_str(&format!(" (max {max})"));
        }
        if !reqs.is_empty() {
            base.push_str(&format!(" and include: {}", reqs.join(", ")));
        }
        base.push('.');
        base
    }
}

pub fn password_lock_reason(user: &MattermostUser) -> Option<String> {
    let auth = user.auth_service.trim().to_ascii_lowercase();
    if auth == "ldap" {
        Some("Password is managed by your LDAP provider.".to_string())
    } else if auth == "saml" {
        Some("Password is managed by your SAML provider.".to_string())
    } else if !auth.is_empty() {
        Some("Password is managed through your login provider.".to_string())
    } else {
        None
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct PasswordDraft {
    pub current_password: String,
    pub new_password: String,
    pub confirm_password: String,
}

impl std::fmt::Debug for PasswordDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordDraft")
            .field("current_password", &"[REDACTED]")
            .field("new_password", &"[REDACTED]")
            .field("confirm_password", &"[REDACTED]")
            .finish()
    }
}

pub fn validate_password_change(
    draft: &PasswordDraft,
    rules: &PasswordRules,
    lock_reason: Option<&str>,
) -> Result<UpdatePasswordRequest, String> {
    if let Some(reason) = lock_reason {
        return Err(reason.to_string());
    }
    if draft.current_password.is_empty() {
        return Err("Current password is required.".to_string());
    }
    if draft.new_password.is_empty() {
        return Err("New password is required.".to_string());
    }
    let char_len = draft.new_password.chars().count();
    if char_len < rules.min_length {
        return Err(format!(
            "Password must be at least {} characters.",
            rules.min_length
        ));
    }
    if let Some(max) = rules.max_length
        && char_len > max
    {
        return Err(format!("Password must be {max} characters or fewer."));
    }
    if rules.require_lowercase && !draft.new_password.chars().any(char::is_lowercase) {
        return Err("Password must contain at least one lowercase letter.".to_string());
    }
    if rules.require_uppercase && !draft.new_password.chars().any(char::is_uppercase) {
        return Err("Password must contain at least one uppercase letter.".to_string());
    }
    if rules.require_number && !draft.new_password.chars().any(char::is_numeric) {
        return Err("Password must contain at least one number.".to_string());
    }
    if rules.require_symbol
        && !draft
            .new_password
            .chars()
            .any(|c| !c.is_alphanumeric() && !c.is_whitespace())
    {
        return Err("Password must contain at least one symbol.".to_string());
    }
    if draft.new_password != draft.confirm_password {
        return Err("New password and confirmation do not match.".to_string());
    }
    Ok(UpdatePasswordRequest {
        current_password: draft.current_password.clone(),
        new_password: draft.new_password.clone(),
    })
}

pub fn format_session_device(session: &UserSession) -> String {
    let mut parts: Vec<String> = Vec::new();
    for key in ["platform", "os", "browser"] {
        if let Some(val) = session.props.get(key).and_then(|v| v.as_str()) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !parts.iter().any(|p| p.eq_ignore_ascii_case(trimmed)) {
                parts.push(trimmed.to_string());
            }
        }
    }
    if !parts.is_empty() {
        return parts.join(" · ");
    }
    let device_id = session.device_id.trim();
    if !device_id.is_empty() {
        return device_id.to_string();
    }
    "Unknown device".to_string()
}

pub fn format_session_ip(session: &UserSession) -> String {
    session
        .props
        .get("ip")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown IP")
        .to_string()
}

pub fn format_security_timestamp(ms: i64, tz: &jiff::tz::TimeZone) -> String {
    if ms <= 0 {
        return "Unknown".to_string();
    }
    let Ok(ts) = jiff::Timestamp::from_millisecond(ms) else {
        return "Unknown".to_string();
    };
    let zdt = ts.to_zoned_datetime(tz.clone());
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        zdt.year(),
        zdt.month(),
        zdt.day(),
        zdt.hour(),
        zdt.minute()
    )
}

pub fn format_audit_action(action: &str) -> String {
    let trimmed = action.trim();
    if trimmed.is_empty() {
        return "Account activity".to_string();
    }
    if trimmed.ends_with("/users/login") {
        "Sign in".to_string()
    } else if trimmed.ends_with("/users/logout") {
        "Sign out".to_string()
    } else if trimmed.ends_with("/password") {
        "Password changed".to_string()
    } else if trimmed.ends_with("/sessions/revoke") {
        "Session revoked".to_string()
    } else if trimmed.ends_with("/users/me") || trimmed.ends_with("/patch") {
        "Profile updated".to_string()
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileModalState {
    pub active_tab: ProfileTab,
    pub expanded_section: Option<ProfileSection>,
    pub expanded_security_section: Option<SecuritySection>,
    pub draft: ProfileDraft,
    pub password_draft: PasswordDraft,
    pub sessions: Vec<UserSession>,
    pub audits: Vec<UserAudit>,
    pub is_refreshing: bool,
    pub is_loading_security: bool,
    pub is_saving: bool,
    pub is_uploading_picture: bool,
    pub revoking_session_id: Option<String>,
    pub error: Option<String>,
    pub security_notice: Option<String>,
}

impl ProfileModalState {
    pub fn open(user: &MattermostUser) -> Self {
        Self {
            active_tab: ProfileTab::Profile,
            expanded_section: None,
            expanded_security_section: None,
            draft: ProfileDraft::from_user(user),
            password_draft: PasswordDraft::default(),
            sessions: Vec::new(),
            audits: Vec::new(),
            is_refreshing: true,
            is_loading_security: false,
            is_saving: false,
            is_uploading_picture: false,
            revoking_session_id: None,
            error: None,
            security_notice: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.is_saving || self.is_uploading_picture || self.revoking_session_id.is_some()
    }

    pub fn can_close(&self) -> bool {
        !self.is_busy()
    }

    pub fn select_tab(&mut self, tab: ProfileTab) -> bool {
        if self.is_busy() {
            return false;
        }
        if self.active_tab != tab {
            self.active_tab = tab;
            self.expanded_section = None;
            self.expanded_security_section = None;
            self.password_draft = PasswordDraft::default();
            self.error = None;
            self.security_notice = None;
        }
        true
    }

    pub fn begin_security_edit(&mut self, section: SecuritySection, user: &MattermostUser) -> bool {
        if self.is_busy() {
            return false;
        }
        if section == SecuritySection::Password && password_lock_reason(user).is_some() {
            return false;
        }
        self.expanded_security_section = Some(section);
        self.error = None;
        self.security_notice = None;
        true
    }

    pub fn cancel_security_edit(&mut self) {
        if self.is_busy() {
            return;
        }
        self.expanded_security_section = None;
        self.password_draft = PasswordDraft::default();
        self.error = None;
    }

    pub fn prepare_password_change(
        &mut self,
        user: &MattermostUser,
        config: &ServerClientConfig,
    ) -> Result<UpdatePasswordRequest, String> {
        if self.is_busy() {
            return Err("Another profile update is already in progress.".to_string());
        }
        let rules = PasswordRules::from_config(config);
        let lock_reason = password_lock_reason(user);
        let req = validate_password_change(&self.password_draft, &rules, lock_reason.as_deref())?;
        self.is_saving = true;
        self.error = None;
        self.security_notice = None;
        Ok(req)
    }

    pub fn finish_password_change_ok(&mut self) {
        self.is_saving = false;
        self.error = None;
        self.expanded_security_section = None;
        self.password_draft = PasswordDraft::default();
        self.security_notice = Some("Password updated successfully.".to_string());
    }

    pub fn finish_password_change_err(&mut self, err: String) {
        self.is_saving = false;
        self.error = Some(err);
    }

    pub fn begin_security_load(&mut self) {
        self.is_loading_security = true;
    }

    pub fn finish_security_load(
        &mut self,
        sessions: Result<Vec<UserSession>, String>,
        audits: Result<Vec<UserAudit>, String>,
    ) {
        self.is_loading_security = false;
        match sessions {
            Ok(list) => self.sessions = list,
            Err(err) => {
                if self.error.is_none() {
                    self.error = Some(err);
                }
            }
        }
        match audits {
            Ok(list) => self.audits = list,
            Err(err) => {
                if self.error.is_none() {
                    self.error = Some(err);
                }
            }
        }
    }

    pub fn begin_revoke_session(&mut self, session_id: &str) -> Result<String, String> {
        if self.is_busy() {
            return Err("Another security action is already in progress.".to_string());
        }
        let trimmed = session_id.trim();
        if trimmed.is_empty() {
            return Err("Session ID is required.".to_string());
        }
        self.revoking_session_id = Some(trimmed.to_string());
        self.error = None;
        self.security_notice = None;
        Ok(trimmed.to_string())
    }

    pub fn finish_revoke_session_ok(&mut self, session_id: &str) {
        self.revoking_session_id = None;
        self.sessions.retain(|s| s.id != session_id);
        self.security_notice = Some("Session revoked.".to_string());
    }

    pub fn finish_revoke_session_err(&mut self, err: String) {
        self.revoking_session_id = None;
        self.error = Some(err);
    }

    pub fn sync_draft_from_user(&mut self, user: &MattermostUser) {
        if self.expanded_section.is_none() && !self.is_saving {
            self.draft = ProfileDraft::from_user(user);
        }
    }

    pub fn finish_refresh(&mut self, user: &MattermostUser, error: Option<String>) {
        self.is_refreshing = false;
        self.sync_draft_from_user(user);
        if let Some(err) = error {
            self.error = Some(err);
        }
    }

    pub fn begin_edit(&mut self, section: ProfileSection, locks: &ProfileLocks) -> bool {
        if self.is_busy() || !locks.can_edit(section) {
            return false;
        }
        self.expanded_section = Some(section);
        self.error = None;
        true
    }

    pub fn cancel_edit(&mut self, user: &MattermostUser) {
        if self.is_busy() {
            return;
        }
        self.expanded_section = None;
        self.draft = ProfileDraft::from_user(user);
        self.error = None;
    }

    pub fn prepare_section_save(
        &mut self,
        section: ProfileSection,
        user: &mut MattermostUser,
        locks: &ProfileLocks,
    ) -> Result<PendingProfileSave, String> {
        if self.is_busy() {
            return Err("Another profile update is already in progress.".to_string());
        }
        if !locks.can_edit(section) {
            return Err("This field is managed by your authentication provider.".to_string());
        }

        let previous_user = user.clone();
        let mut request = UpdateUserProfileRequest::default();

        match section {
            ProfileSection::FullName => {
                if !locks.first_name.locked {
                    let first = validate_optional_text(&self.draft.first_name, "First Name", 64)?;
                    user.first_name = first.clone();
                    request.first_name = Some(first);
                }
                if !locks.last_name.locked {
                    let last = validate_optional_text(&self.draft.last_name, "Last Name", 64)?;
                    user.last_name = last.clone();
                    request.last_name = Some(last);
                }
            }
            ProfileSection::Username => {
                let username = validate_username(&self.draft.username)?;
                user.username = username.clone();
                request.username = Some(username);
            }
            ProfileSection::Nickname => {
                let nickname = validate_optional_text(&self.draft.nickname, "Nickname", 64)?;
                user.nickname = nickname.clone();
                request.nickname = Some(nickname);
            }
            ProfileSection::Position => {
                let position = validate_optional_text(&self.draft.position, "Position", 128)?;
                user.position = position.clone();
                request.position = Some(position);
            }
            ProfileSection::Email => {
                let email = validate_email(&self.draft.email)?;
                user.email = email.clone();
                request.email = Some(email);
            }
        }

        self.is_saving = true;
        self.error = None;

        Ok(PendingProfileSave {
            previous_user,
            request,
        })
    }

    pub fn finish_save_ok(&mut self, updated_user: &MattermostUser) {
        self.is_saving = false;
        self.error = None;
        self.expanded_section = None;
        self.draft = ProfileDraft::from_user(updated_user);
    }

    pub fn finish_save_err(
        &mut self,
        err: String,
        user: &mut MattermostUser,
        pending: &PendingProfileSave,
    ) {
        self.is_saving = false;
        self.error = Some(err);
        *user = pending.previous_user.clone();
    }

    pub fn begin_picture_action(&mut self, locks: &ProfileLocks) -> Result<(), String> {
        if self.is_busy() {
            return Err("Another profile update is already in progress.".to_string());
        }
        if locks.profile_picture.locked {
            return Err(locks
                .profile_picture
                .reason
                .clone()
                .unwrap_or_else(|| "Profile picture is locked.".to_string()));
        }
        self.is_uploading_picture = true;
        self.error = None;
        Ok(())
    }

    pub fn finish_picture_ok(&mut self) {
        self.is_uploading_picture = false;
        self.error = None;
        self.expanded_section = None;
    }

    pub fn finish_picture_err(&mut self, err: String) {
        self.is_uploading_picture = false;
        self.error = Some(err);
    }
}

fn render_profile_section(
    section: ProfileSection,
    key: &str,
    title: &str,
    summary: String,
    locked_reason: Option<&str>,
    modal: &ProfileModalState,
    editor_children: Vec<AnyElement>,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_section == Some(section);
    if !is_expanded {
        return div()
            .id(SharedString::from(format!("profile-row-{key}")))
            .h_flex()
            .w_full()
            .items_start()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new(title.to_string())
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground),
                            )
                            .when(locked_reason.is_some(), |this| {
                                this.child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_1()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(cx.theme().secondary)
                                        .child(icon(
                                            AssetIconName::Lock,
                                            11.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .child(
                                            Label::new("Locked")
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground),
                                        ),
                                )
                            }),
                    )
                    .child(
                        Label::new(summary)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .when_some(locked_reason, |this, reason| {
                        this.child(
                            Label::new(reason.to_string())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                    }),
            )
            .when(locked_reason.is_none(), |this| {
                this.child(
                    Button::new(SharedString::from(format!("profile-edit-{key}")))
                        .small()
                        .ghost()
                        .disabled(modal.is_busy())
                        .label("Edit")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_profile_edit(section, window, cx);
                        })),
                )
            })
            .into_any_element();
    }

    let is_saving = modal.is_saving;
    div()
        .id(SharedString::from(format!("profile-editor-{key}")))
        .v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .bg(cx.theme().secondary)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Label::new(title.to_string())
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground),
        )
        .child(div().v_flex().w_full().gap_2().children(editor_children))
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .pt_1()
                .child(
                    Button::new(SharedString::from(format!("profile-save-{key}")))
                        .small()
                        .primary()
                        .disabled(is_saving)
                        .label(if is_saving { "Saving..." } else { "Save" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.save_profile_section(section, cx);
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("profile-cancel-{key}")))
                        .small()
                        .ghost()
                        .disabled(is_saving)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_profile_edit(cx);
                        })),
                ),
        )
        .into_any_element()
}

fn render_profile_picture_section(
    app: &LoginApp,
    user: &MattermostUser,
    locks: &ProfileLocks,
    modal: &ProfileModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let avatar = app.avatar_image(&user.id);
    let initials = user.initials();
    let locked_reason = locks.profile_picture.reason.as_deref();
    let is_busy = modal.is_busy();

    div()
        .id("profile-row-picture")
        .v_flex()
        .w_full()
        .gap_3()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(
                    Label::new("Profile Picture")
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .when(locked_reason.is_some(), |this| {
                    this.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .bg(cx.theme().secondary)
                            .child(icon(
                                AssetIconName::Lock,
                                11.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new("Locked")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                }),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(64.))
                        .rounded_full()
                        .bg(cx.theme().muted)
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(match avatar {
                            Some(image) => render_avatar_image(image),
                            None => Label::new(initials)
                                .text_base()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .into_any_element(),
                        }),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_2()
                        .when_some(locked_reason, |this, reason| {
                            this.child(
                                Label::new(reason.to_string())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                        .when(locked_reason.is_none(), |this| {
                            this.child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("profile-picture-upload-btn")
                                            .small()
                                            .primary()
                                            .disabled(is_busy)
                                            .label(if modal.is_uploading_picture {
                                                "Uploading..."
                                            } else {
                                                "Select Image"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.upload_profile_picture(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("profile-picture-remove-btn")
                                            .small()
                                            .ghost()
                                            .disabled(is_busy)
                                            .label("Remove")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.delete_profile_picture(cx);
                                            })),
                                    ),
                            )
                            .child(
                                Label::new("Upload a PNG, JPEG, or GIF image for your profile.")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        }),
                ),
        )
        .into_any_element()
}

fn render_security_tab_sections(
    app: &LoginApp,
    user: &MattermostUser,
    modal: &ProfileModalState,
    cx: &mut Context<LoginApp>,
) -> Vec<AnyElement> {
    let tz = app.display_settings().timezone;
    let rules = PasswordRules::from_config(&app.server_client_config);
    let lock_reason = password_lock_reason(user);
    let password_expanded = modal.expanded_security_section == Some(SecuritySection::Password);
    let is_busy = modal.is_busy();

    let password_section =
        if !password_expanded {
            div()
                .id("security-row-password")
                .h_flex()
                .w_full()
                .items_start()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Label::new("Password")
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground),
                                )
                                .when(lock_reason.is_some(), |this| {
                                    this.child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_1()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(px(4.))
                                            .bg(cx.theme().secondary)
                                            .child(icon(
                                                AssetIconName::Lock,
                                                11.,
                                                cx.theme().muted_foreground,
                                                cx,
                                            ))
                                            .child(
                                                Label::new("Locked")
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground),
                                            ),
                                    )
                                }),
                        )
                        .child(
                            Label::new(lock_reason.clone().unwrap_or_else(|| {
                                "Click 'Edit' to update your password".to_string()
                            }))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                        ),
                )
                .when(lock_reason.is_none(), |this| {
                    this.child(
                        Button::new("security-edit-password")
                            .small()
                            .ghost()
                            .disabled(is_busy)
                            .label("Edit")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.begin_security_edit(SecuritySection::Password, window, cx);
                            })),
                    )
                })
                .into_any_element()
        } else {
            let is_saving = modal.is_saving;
            div()
                .id("security-editor-password")
                .v_flex()
                .w_full()
                .gap_3()
                .p_4()
                .bg(cx.theme().secondary)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    Label::new("Password")
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    div()
                        .v_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    Label::new("Current Password")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(Input::new(&app.profile_current_password_input).small()),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    Label::new("New Password")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(Input::new(&app.profile_new_password_input).small()),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    Label::new("Confirm New Password")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(Input::new(&app.profile_confirm_password_input).small()),
                        )
                        .child(
                            Label::new(rules.requirements_summary())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .pt_1()
                        .child(
                            Button::new("security-save-password")
                                .small()
                                .primary()
                                .disabled(is_saving)
                                .label(if is_saving { "Saving..." } else { "Save" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_password_change(window, cx);
                                })),
                        )
                        .child(
                            Button::new("security-cancel-password")
                                .small()
                                .ghost()
                                .disabled(is_saving)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cancel_security_edit(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        };

    let sessions_section = div()
        .id("security-section-sessions")
        .v_flex()
        .w_full()
        .gap_2()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .v_flex()
                        .gap_0p5()
                        .child(
                            Label::new("Active Sessions")
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            Label::new("Review signed-in devices and revoke sessions you do not recognize.")
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    Button::new("security-refresh-sessions")
                        .small()
                        .ghost()
                        .disabled(modal.is_loading_security || is_busy)
                        .label(if modal.is_loading_security {
                            "Loading..."
                        } else {
                            "Refresh"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_profile_security_data(cx);
                        })),
                ),
        )
        .when(modal.is_loading_security && modal.sessions.is_empty(), |this| {
            this.child(
                Label::new("Loading active sessions...")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
        })
        .when(!modal.is_loading_security && modal.sessions.is_empty(), |this| {
            this.child(
                Label::new("No active sessions found.")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
        })
        .children(modal.sessions.iter().enumerate().map(|(idx, sess)| {
            let session_id = sess.id.clone();
            let is_revoking = modal.revoking_session_id.as_deref() == Some(sess.id.as_str());
            let device = format_session_device(sess);
            let ip = format_session_ip(sess);
            let last_active = format_security_timestamp(sess.last_activity_at, &tz);

            div()
                .id(SharedString::from(format!("security-session-{idx}")))
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .p_2p5()
                .rounded(px(6.))
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_0p5()
                        .child(
                            Label::new(device)
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            Label::new(format!("IP: {ip} · Last active: {last_active}"))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    Button::new(SharedString::from(format!("security-revoke-{idx}")))
                        .small()
                        .ghost()
                        .disabled(is_busy)
                        .label(if is_revoking { "Revoking..." } else { "Revoke" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.revoke_profile_session(session_id.clone(), cx);
                        })),
                )
                .into_any_element()
        }))
        .into_any_element();

    let audits_section = div()
        .id("security-section-audits")
        .v_flex()
        .w_full()
        .gap_2()
        .px_4()
        .py_3()
        .child(
            div()
                .v_flex()
                .gap_0p5()
                .child(
                    Label::new("Access History")
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    Label::new("Recent sign-ins and account security events.")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .when(
            modal.is_loading_security && modal.audits.is_empty(),
            |this| {
                this.child(
                    Label::new("Loading access history...")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            },
        )
        .when(
            !modal.is_loading_security && modal.audits.is_empty(),
            |this| {
                this.child(
                    Label::new("No recent access history.")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            },
        )
        .children(
            modal
                .audits
                .iter()
                .take(25)
                .enumerate()
                .map(|(idx, audit)| {
                    let action = format_audit_action(&audit.action);
                    let ts = format_security_timestamp(audit.create_at, &tz);
                    let ip = if audit.ip_address.trim().is_empty() {
                        "Unknown IP"
                    } else {
                        audit.ip_address.trim()
                    };
                    let details = if audit.extra_info.trim().is_empty() {
                        format!("{ts} · IP: {ip}")
                    } else {
                        format!("{ts} · IP: {ip} · {}", audit.extra_info.trim())
                    };

                    div()
                        .id(SharedString::from(format!("security-audit-{idx}")))
                        .v_flex()
                        .w_full()
                        .gap_0p5()
                        .p_2p5()
                        .rounded(px(6.))
                        .bg(cx.theme().secondary)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(
                            Label::new(action)
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            Label::new(details)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element()
                }),
        )
        .into_any_element();

    vec![password_section, sessions_section, audits_section]
}

pub fn render_profile_modal(
    app: &LoginApp,
    modal: &ProfileModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let Some(session) = app.session.as_ref() else {
        return div().into_any_element();
    };
    let user = &session.user;
    let locks = ProfileLocks::from_user_and_config(user, &app.server_client_config);

    let full_name_summary = {
        let joined = format!("{} {}", user.first_name.trim(), user.last_name.trim())
            .trim()
            .to_string();
        if joined.is_empty() {
            "Click 'Edit' to add your full name".to_string()
        } else {
            joined
        }
    };
    let full_name_inputs = vec![
        div()
            .v_flex()
            .gap_1()
            .when(!locks.first_name.locked, |this| {
                this.child(
                    Label::new("First Name")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(Input::new(&app.profile_first_name_input).small())
            })
            .when(locks.first_name.locked, |this| {
                this.child(
                    Label::new(
                        locks
                            .first_name
                            .reason
                            .clone()
                            .unwrap_or_else(|| "First Name is locked.".to_string()),
                    )
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
                )
            })
            .into_any_element(),
        div()
            .v_flex()
            .gap_1()
            .when(!locks.last_name.locked, |this| {
                this.child(
                    Label::new("Last Name")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(Input::new(&app.profile_last_name_input).small())
            })
            .when(locks.last_name.locked, |this| {
                this.child(
                    Label::new(
                        locks
                            .last_name
                            .reason
                            .clone()
                            .unwrap_or_else(|| "Last Name is locked.".to_string()),
                    )
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
                )
            })
            .into_any_element(),
    ];

    let nickname_summary = if user.nickname.trim().is_empty() {
        "Click 'Edit' to add a nickname".to_string()
    } else {
        user.nickname.clone()
    };
    let position_summary = if user.position.trim().is_empty() {
        "Click 'Edit' to add a position".to_string()
    } else {
        user.position.clone()
    };

    let sections = match modal.active_tab {
        ProfileTab::Profile => vec![
            render_profile_section(
                ProfileSection::FullName,
                "full-name",
                "Full Name",
                full_name_summary,
                if locks.full_name_locked() {
                    locks.full_name_reason()
                } else {
                    None
                },
                modal,
                full_name_inputs,
                cx,
            ),
            render_profile_section(
                ProfileSection::Username,
                "username",
                "Username",
                format!("@{}", user.username),
                locks.username.reason.as_deref(),
                modal,
                vec![
                    Input::new(&app.profile_username_input)
                        .small()
                        .into_any_element(),
                ],
                cx,
            ),
            render_profile_section(
                ProfileSection::Nickname,
                "nickname",
                "Nickname",
                nickname_summary,
                locks.nickname.reason.as_deref(),
                modal,
                vec![
                    Input::new(&app.profile_nickname_input)
                        .small()
                        .into_any_element(),
                ],
                cx,
            ),
            render_profile_section(
                ProfileSection::Position,
                "position",
                "Position",
                position_summary,
                locks.position.reason.as_deref(),
                modal,
                vec![
                    Input::new(&app.profile_position_input)
                        .small()
                        .into_any_element(),
                ],
                cx,
            ),
            render_profile_section(
                ProfileSection::Email,
                "email",
                "Email",
                user.email.clone(),
                locks.email.reason.as_deref(),
                modal,
                vec![
                    Input::new(&app.profile_email_input)
                        .small()
                        .into_any_element(),
                ],
                cx,
            ),
            render_profile_picture_section(app, user, &locks, modal, cx),
        ],
        ProfileTab::Security => render_security_tab_sections(app, user, modal, cx),
    };

    div()
        .id("profile-modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_profile_modal(cx);
            }),
        )
        .child(
            div()
                .id("profile-modal-card")
                .v_flex()
                .w(px(760.))
                .h(px(560.))
                .max_w(px(760.))
                .max_h(px(560.))
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .overflow_hidden()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .h(px(52.))
                        .px_4()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(icon(AssetIconName::User, 16., cx.theme().foreground, cx))
                                .child(
                                    Label::new("Profile")
                                        .text_base()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground),
                                )
                                .when(modal.is_refreshing, |this| {
                                    this.child(
                                        Label::new("Refreshing...")
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("profile-modal-close-btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(28.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .child(icon(AssetIconName::X, 15., cx.theme().muted_foreground, cx))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_profile_modal(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            div()
                                .v_flex()
                                .w(px(190.))
                                .h_full()
                                .p_2()
                                .gap_1()
                                .bg(cx.theme().secondary)
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .children(
                                    [
                                        (
                                            ProfileTab::Profile,
                                            "profile",
                                            "Profile",
                                            AssetIconName::User,
                                        ),
                                        (
                                            ProfileTab::Security,
                                            "security",
                                            "Security",
                                            AssetIconName::Lock,
                                        ),
                                    ]
                                    .into_iter()
                                    .map(
                                        |(tab, key, label, tab_icon)| {
                                            let is_active = modal.active_tab == tab;
                                            let fg = if is_active {
                                                cx.theme().accent_foreground
                                            } else {
                                                cx.theme().foreground
                                            };
                                            div()
                                                .id(SharedString::from(format!(
                                                    "profile-tab-{key}"
                                                )))
                                                .h_flex()
                                                .w_full()
                                                .items_center()
                                                .gap_2()
                                                .px_3()
                                                .py_2()
                                                .rounded(px(6.))
                                                .cursor_pointer()
                                                .when(is_active, |s| s.bg(cx.theme().accent))
                                                .when(!is_active, |s| {
                                                    s.hover(|h| h.bg(cx.theme().secondary_hover))
                                                })
                                                .child(icon(tab_icon, 14., fg, cx))
                                                .child(
                                                    Label::new(label)
                                                        .text_sm()
                                                        .font_medium()
                                                        .text_color(fg),
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.select_profile_tab(tab, window, cx);
                                                    },
                                                ))
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .v_flex()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(
                                    div()
                                        .px_4()
                                        .py_3()
                                        .border_b_1()
                                        .border_color(cx.theme().border)
                                        .child(
                                            Label::new(modal.active_tab.header_title())
                                                .text_sm()
                                                .font_semibold()
                                                .text_color(cx.theme().foreground),
                                        ),
                                )
                                .when_some(modal.security_notice.clone(), |this, notice| {
                                    this.child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .mx_4()
                                            .mt_3()
                                            .px_3()
                                            .py_2()
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(cx.theme().primary)
                                            .bg(cx.theme().secondary)
                                            .child(icon(
                                                AssetIconName::Check,
                                                14.,
                                                cx.theme().primary,
                                                cx,
                                            ))
                                            .child(
                                                Label::new(notice)
                                                    .text_xs()
                                                    .text_color(cx.theme().foreground),
                                            ),
                                    )
                                })
                                .when_some(modal.error.clone(), |this, err| {
                                    this.child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .mx_4()
                                            .mt_3()
                                            .px_3()
                                            .py_2()
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(cx.theme().danger)
                                            .bg(cx.theme().secondary)
                                            .child(icon(
                                                AssetIconName::CircleAlert,
                                                14.,
                                                cx.theme().danger,
                                                cx,
                                            ))
                                            .child(
                                                Label::new(err)
                                                    .text_xs()
                                                    .text_color(cx.theme().danger),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .id("profile-modal-scroll")
                                        .v_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .overflow_y_scrollbar()
                                        .children(sections),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_user() -> MattermostUser {
        MattermostUser {
            id: "u1".to_string(),
            username: "ada".to_string(),
            email: "ada@example.com".to_string(),
            first_name: "Ada".to_string(),
            last_name: "Lovelace".to_string(),
            nickname: "Countess".to_string(),
            position: "Mathematician".to_string(),
            auth_service: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn profile_modal_opens_on_profile_tab_with_user_draft() {
        let user = sample_user();
        let modal = ProfileModalState::open(&user);
        assert_eq!(modal.active_tab, ProfileTab::Profile);
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft.first_name, "Ada");
        assert_eq!(modal.draft.last_name, "Lovelace");
        assert_eq!(modal.draft.username, "ada");
        assert_eq!(modal.draft.nickname, "Countess");
        assert_eq!(modal.draft.position, "Mathematician");
        assert_eq!(modal.draft.email, "ada@example.com");
        assert!(modal.can_close());
    }

    #[test]
    fn profile_locks_honor_ldap_saml_and_external_auth() {
        let mut user = sample_user();
        let mut cfg = ServerClientConfig::default();

        // Native email/password user: everything unlocked
        let locks = ProfileLocks::from_user_and_config(&user, &cfg);
        assert!(!locks.full_name_locked());
        assert!(!locks.username.locked);
        assert!(!locks.email.locked);
        assert!(!locks.profile_picture.locked);

        // LDAP user with specific attribute locks
        user.auth_service = "ldap".to_string();
        cfg.ldap_first_name_attribute_set = "true".to_string();
        cfg.ldap_last_name_attribute_set = "true".to_string();
        cfg.ldap_nickname_attribute_set = "false".to_string();
        cfg.ldap_position_attribute_set = "true".to_string();
        cfg.ldap_picture_attribute_set = "true".to_string();
        let ldap_locks = ProfileLocks::from_user_and_config(&user, &cfg);
        assert!(ldap_locks.full_name_locked());
        assert!(ldap_locks.full_name_reason().is_some());
        assert!(ldap_locks.username.locked);
        assert!(!ldap_locks.nickname.locked);
        assert!(ldap_locks.position.locked);
        assert!(ldap_locks.email.locked);
        assert!(ldap_locks.profile_picture.locked);

        // External OAuth (e.g., gitlab): email locked, other fields unlocked
        user.auth_service = "gitlab".to_string();
        let oauth_locks = ProfileLocks::from_user_and_config(&user, &cfg);
        assert!(!oauth_locks.full_name_locked());
        assert!(!oauth_locks.username.locked);
        assert!(oauth_locks.email.locked);
        assert!(!oauth_locks.profile_picture.locked);
    }

    #[test]
    fn begin_edit_refuses_locked_sections() {
        let mut user = sample_user();
        user.auth_service = "saml".to_string();
        let cfg = ServerClientConfig::default();
        let locks = ProfileLocks::from_user_and_config(&user, &cfg);
        let mut modal = ProfileModalState::open(&user);

        assert!(!modal.begin_edit(ProfileSection::Username, &locks));
        assert_eq!(modal.expanded_section, None);

        assert!(!modal.begin_edit(ProfileSection::Email, &locks));
        assert_eq!(modal.expanded_section, None);

        assert!(modal.begin_edit(ProfileSection::Nickname, &locks));
        assert_eq!(modal.expanded_section, Some(ProfileSection::Nickname));
    }

    #[test]
    fn prepare_section_save_validates_username_and_email() {
        let mut user = sample_user();
        let locks = ProfileLocks::default();
        let mut modal = ProfileModalState::open(&user);

        modal.begin_edit(ProfileSection::Username, &locks);
        modal.draft.username = "invalid user!".to_string();
        assert!(
            modal
                .prepare_section_save(ProfileSection::Username, &mut user, &locks)
                .is_err()
        );
        assert_eq!(user.username, "ada");

        modal.begin_edit(ProfileSection::Email, &locks);
        modal.draft.email = "not-an-email".to_string();
        assert!(
            modal
                .prepare_section_save(ProfileSection::Email, &mut user, &locks)
                .is_err()
        );
        assert_eq!(user.email, "ada@example.com");
    }

    #[test]
    fn prepare_section_save_optimistically_updates_and_rolls_back_on_error() {
        let mut user = sample_user();
        let locks = ProfileLocks::default();
        let mut modal = ProfileModalState::open(&user);

        assert!(modal.begin_edit(ProfileSection::FullName, &locks));
        modal.draft.first_name = "Grace".to_string();
        modal.draft.last_name = "Hopper".to_string();

        let pending = modal
            .prepare_section_save(ProfileSection::FullName, &mut user, &locks)
            .expect("valid full name save");
        assert!(modal.is_saving);
        assert!(!modal.can_close());
        assert_eq!(user.first_name, "Grace");
        assert_eq!(user.last_name, "Hopper");
        assert_eq!(pending.request.first_name.as_deref(), Some("Grace"));
        assert_eq!(pending.request.last_name.as_deref(), Some("Hopper"));
        assert!(pending.request.email.is_none());

        modal.finish_save_err("Server rejected update".to_string(), &mut user, &pending);
        assert!(!modal.is_saving);
        assert!(modal.can_close());
        assert_eq!(modal.error.as_deref(), Some("Server rejected update"));
        assert_eq!(user.first_name, "Ada");
        assert_eq!(user.last_name, "Lovelace");
    }

    #[test]
    fn picture_action_honors_ldap_lock_and_busy_state() {
        let mut user = sample_user();
        let mut cfg = ServerClientConfig::default();
        user.auth_service = "ldap".to_string();
        cfg.ldap_picture_attribute_set = "true".to_string();
        let locked = ProfileLocks::from_user_and_config(&user, &cfg);

        let mut modal = ProfileModalState::open(&user);
        assert!(modal.begin_picture_action(&locked).is_err());
        assert!(!modal.is_uploading_picture);

        let unlocked = ProfileLocks::default();
        assert!(modal.begin_picture_action(&unlocked).is_ok());
        assert!(modal.is_uploading_picture);
        assert!(!modal.can_close());

        modal.finish_picture_ok();
        assert!(!modal.is_uploading_picture);
        assert!(modal.can_close());

        assert!(modal.begin_picture_action(&unlocked).is_ok());
        modal.finish_picture_err("Upload failed".to_string());
        assert!(!modal.is_uploading_picture);
        assert_eq!(modal.error.as_deref(), Some("Upload failed"));
    }

    #[test]
    fn password_rules_parse_server_client_config_and_validate() {
        let cfg = ServerClientConfig {
            password_minimum_length: "10".to_string(),
            password_maximum_length: "20".to_string(),
            password_require_lowercase: "true".to_string(),
            password_require_uppercase: "true".to_string(),
            password_require_number: "true".to_string(),
            password_require_symbol: "true".to_string(),
            ..Default::default()
        };
        let rules = PasswordRules::from_config(&cfg);
        assert_eq!(rules.min_length, 10);
        assert_eq!(rules.max_length, Some(20));

        // Missing current password
        let mut draft = PasswordDraft {
            current_password: "".to_string(),
            new_password: "ValidPassword1!".to_string(),
            confirm_password: "ValidPassword1!".to_string(),
        };
        assert!(validate_password_change(&draft, &rules, None).is_err());

        // Too short
        draft.current_password = "OldPassword1!".to_string();
        draft.new_password = "Short1!".to_string();
        draft.confirm_password = "Short1!".to_string();
        assert!(validate_password_change(&draft, &rules, None).is_err());

        // Missing symbol
        draft.new_password = "ValidPassword12".to_string();
        draft.confirm_password = "ValidPassword12".to_string();
        assert!(validate_password_change(&draft, &rules, None).is_err());

        // Mismatch confirm
        draft.new_password = "ValidPassword1!".to_string();
        draft.confirm_password = "OtherPassword1!".to_string();
        assert!(validate_password_change(&draft, &rules, None).is_err());

        // Valid
        draft.confirm_password = "ValidPassword1!".to_string();
        let req = validate_password_change(&draft, &rules, None).expect("valid password");
        assert_eq!(req.current_password, "OldPassword1!");
        assert_eq!(req.new_password, "ValidPassword1!");
    }

    #[test]
    fn password_change_blocked_for_external_auth_services() {
        let mut user = sample_user();
        user.auth_service = "ldap".to_string();
        let mut modal = ProfileModalState::open(&user);
        assert!(modal.select_tab(ProfileTab::Security));
        assert_eq!(modal.active_tab, ProfileTab::Security);
        assert!(!modal.begin_security_edit(SecuritySection::Password, &user));

        modal.password_draft = PasswordDraft {
            current_password: "old".to_string(),
            new_password: "NewPassword1!".to_string(),
            confirm_password: "NewPassword1!".to_string(),
        };
        assert!(
            modal
                .prepare_password_change(&user, &ServerClientConfig::default())
                .is_err()
        );
        assert!(!modal.is_saving);
    }

    #[test]
    fn security_tab_sessions_and_audits_lifecycle() {
        let user = sample_user();
        let mut modal = ProfileModalState::open(&user);
        assert!(modal.select_tab(ProfileTab::Security));
        modal.begin_security_load();
        assert!(modal.is_loading_security);

        let session_item = crate::mattermost::UserSession {
            id: "s1".to_string(),
            last_activity_at: 1700001234000,
            props: serde_json::from_value(serde_json::json!({
                "platform": "Linux",
                "browser": "Desktop App",
                "ip": "10.0.0.2"
            }))
            .unwrap(),
            ..Default::default()
        };
        let audit_item = crate::mattermost::UserAudit {
            id: "a1".to_string(),
            create_at: 1700001234000,
            action: "/api/v4/users/login".to_string(),
            ip_address: "10.0.0.2".to_string(),
            ..Default::default()
        };
        modal.finish_security_load(Ok(vec![session_item.clone()]), Ok(vec![audit_item]));
        assert!(!modal.is_loading_security);
        assert_eq!(modal.sessions.len(), 1);
        assert_eq!(modal.audits.len(), 1);
        assert_eq!(format_session_device(&session_item), "Linux · Desktop App");
        assert_eq!(format_session_ip(&session_item), "10.0.0.2");
        assert_eq!(format_audit_action("/api/v4/users/login"), "Sign in");

        // Revoke session
        let rev_id = modal.begin_revoke_session("s1").expect("begin revoke");
        assert_eq!(rev_id, "s1");
        assert!(modal.is_busy());
        assert!(!modal.can_close());
        assert!(!modal.select_tab(ProfileTab::Profile));

        modal.finish_revoke_session_ok("s1");
        assert!(!modal.is_busy());
        assert!(modal.sessions.is_empty());
        assert_eq!(modal.security_notice.as_deref(), Some("Session revoked."));
    }
}
