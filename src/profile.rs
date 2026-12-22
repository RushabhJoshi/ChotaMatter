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
use crate::mattermost::{MattermostUser, ServerClientConfig, UpdateUserProfileRequest};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileTab {
    Profile,
}

impl ProfileTab {
    pub fn header_title(self) -> &'static str {
        match self {
            Self::Profile => "Profile Settings",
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
pub struct ProfileModalState {
    pub active_tab: ProfileTab,
    pub expanded_section: Option<ProfileSection>,
    pub draft: ProfileDraft,
    pub is_refreshing: bool,
    pub is_saving: bool,
    pub is_uploading_picture: bool,
    pub error: Option<String>,
}

impl ProfileModalState {
    pub fn open(user: &MattermostUser) -> Self {
        Self {
            active_tab: ProfileTab::Profile,
            expanded_section: None,
            draft: ProfileDraft::from_user(user),
            is_refreshing: true,
            is_saving: false,
            is_uploading_picture: false,
            error: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.is_saving || self.is_uploading_picture
    }

    pub fn can_close(&self) -> bool {
        !self.is_busy()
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

    let sections = vec![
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
    ];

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
                                .child(
                                    div()
                                        .id("profile-tab-profile")
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .bg(cx.theme().accent)
                                        .child(icon(
                                            AssetIconName::User,
                                            14.,
                                            cx.theme().accent_foreground,
                                            cx,
                                        ))
                                        .child(
                                            Label::new("Profile")
                                                .text_sm()
                                                .font_medium()
                                                .text_color(cx.theme().accent_foreground),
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
}
