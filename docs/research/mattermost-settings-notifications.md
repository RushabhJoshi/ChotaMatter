# Mattermost Settings Notifications Tab & Notification Behaviour — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/mattermost`** (default branch `master`): `337442fe8ea6eba5d8e7b5849a5e759d7b880c81`
- **`mattermost/desktop`** (default branch `master`): `5ee33b8698c53b033afb973a1c8b570edf63848d`

(Both SHAs from `git ls-remote <repo> HEAD`, and confirmed with `git rev-parse HEAD` in the shallow clones that were read.)

**Citation shorthand.** `NS` = `mattermost/mattermost: webapp/channels/src/components/user_settings/notifications`. `server` = `mattermost/mattermost: server/...`. API docs source = `mattermost/mattermost: api/v4/source/...` (the OpenAPI source that publishes to api.mattermost.com). All line ranges refer to the pinned SHAs.

> [!NOTE]
> docs.mattermost.com (`/preferences/manage-your-notifications`) is a client-rendered page. The fetch returned HTTP 200 but no extractable body text, so **no claim below is cited to it**. Labels and behaviour come from source. See Open Questions.

---

## 1. Repo Boundary: Desktop Shell vs Web App

The desktop app has two unrelated "notifications" surfaces:

| Concern | Owner | Storage | Transport |
|---|---|---|---|
| Shell OS-integration prefs (`showUnreadBadge`, `notifications.flashWindow`, `notifications.bounceIcon*`) | `mattermost/desktop` Settings modal → *Notifications* category | local `config.json` | Electron IPC only. No server calls (`src/renderer/components/SettingsModal/index.tsx`, see `mattermost-settings-display.md` §1.2) |
| Per-user notification prefs (level, sounds, keywords, email, push, auto-reply) | `mattermost/mattermost` webapp → User Settings → Notifications tab | server `users.notify_props` (+ one preference) | REST `PUT /api/v4/users/me/patch` and `PUT /api/v4/users/{id}/preferences` |

The webapp running inside the desktop `WebContentsView` decides **whether** to notify and **which sound**; it then hands the finished notification to the desktop main process via `window.desktopAPI.sendNotification`, which shows the OS notification and does the flash/bounce/sound side effects (§4).

### 1.1 Desktop `notifications` category (`definition.tsx`)

Category block: `mattermost/desktop: src/renderer/components/SettingsModal/definition.tsx#L274-L326` (title "Notifications", icon `bell-outline`; next category `language` starts at `#L328`). It contains exactly two settings:

| Setting id | Component | Platform condition | Label / help text | Config key | Default |
|---|---|---|---|---|---|
| `showUnreadBadge` (`definition.tsx#L284-L321`) | `CheckSetting` | `condition: platform === 'darwin' \|\| 'win32'` (hidden on Linux) | Heading "Unread Badge". Label: win32 "Show red badge on taskbar icon to indicate unread messages"; mac "Show red badge on Dock icon to indicate unread messages". Sub-label: "Regardless of this setting, mentions are always indicated with a red badge and item count on the taskbar icon." (Dock variant on mac) | `showUnreadBadge: boolean` (`src/types/config.ts#L47`) | `true` (`src/common/config/defaultPreferences.ts#L43`) |
| `notifications` (`definition.tsx#L322-L325`) → `NotificationSetting` | platform-switched component | see below | see below | `notifications: {flashWindow, bounceIcon, bounceIconType}` (`src/types/config.ts#L42-L46`) | `{flashWindow: linux ? 0 : 2, bounceIcon: true, bounceIconType: 'informational'}` (`defaultPreferences.ts#L38-L42`) |

`NotificationSetting` (`mattermost/desktop: src/renderer/components/SettingsModal/components/NotificationSetting.tsx#L11-L100`):
- **macOS** (`#L18-L65`): `RadioSetting` `notifications.bounceIconType`, heading "Bounce the Dock icon", options **"Once"** → `informational`, **"Until I open the app"** → `critical`, **"Never"** → `''`. Saving writes `bounceIcon: Boolean(v)` and `bounceIconType: v` together (`#L23-L26`).
- **Windows/Linux** (`#L67-L100`): `CheckSetting` `flashWindow`, label "Flash taskbar icon when a new message is received", help "If enabled, the taskbar icon will flash for a few seconds when a new message is received."; on Linux adds "**NOTE:** This functionality may not work with all Linux window managers." Saved as `flashWindow: v ? 2 : 0` (Validator allows `0 | 2`: `src/common/Validator.ts#L93`).

Where each is used:
- `flashWindow` / `bounceIcon*` → `flashFrame()` in `mattermost/desktop: src/main/notifications/index.ts#L345-L354`: linux/win32 `MainWindow.get()?.flashFrame(true)` when `flashWindow` truthy; darwin `app.dock?.bounce(bounceIconType)` when `bounceIcon && bounceIconType`. Called from the mention path (`index.ts#L142-L148`, skipped under OS DND), download notifications (`#L185-L192`) and upgrade notifications (`#L228-L234`). No explicit `flashFrame(false)` exists in `src/` (grep); un-flash relies on Electron/OS clearing on focus (inference, unverified).
- `showUnreadBadge` → `setUnreadBadgeSetting` (`src/main/app/config.ts#L74`) → `src/app/system/badge.ts#L136-L139` and used by `showBadgeWindows` (`badge.ts#L85-L99`) and `showBadgeOSX` (`badge.ts#L101-L111`). Mention count always wins; "•" unread dot only if setting on; session-expired "!" last. Linux just `app.setBadgeCount(mentions + expired)` (`badge.ts#L113-L116`) and ignores the setting. Windows caps at `MAX_WIN_COUNT` and shows "N+" (`badge.ts#L86-L89`).
- Tray icon unread/mention state is **not** gated by `showUnreadBadge`: `src/app/system/tray/tray.ts#L157-L167`.
- Counts originate in the webapp: `unreads_status_handler.tsx#L72-L83` calls `DesktopApp.updateUnreadsAndMentions(isUnread, mentionCount)` (`mattermost/mattermost: webapp/channels/src/utils/desktop_api.ts#L278-L279`) → preload `setUnreadsAndMentions` (`mattermost/desktop: src/app/preload/externalAPI.ts#L95`) → `UNREADS_AND_MENTIONS` → `AppState.updateUnreadsAndMentionsPerServer` (`src/app/views/webContentsManager.ts#L247-L259`) → `UPDATE_APPSTATE_TOTALS` (`src/common/appState.ts#L137`) → badge + tray.
- **Not in desktop settings:** sounds, DND, desktop/push/email level, keywords. There is no desktop-side sound setting; the sound name comes from the server-stored user pref. OS DND is read by the desktop (§4.3), not configured by it.

### 1.2 Contrast with the web app tab

The web app tab (`NS/user_settings_notifications.tsx`) is mounted by `UserSettingsModal` (see `mattermost-settings-display.md` §1.1) and is the only place user-level notification preferences are edited. The desktop settings never touch `notify_props`.

---

## 2. Web App Notifications Tab

### 2.1 Props and visibility flags

`NS/index.ts#L34-L53` derives, from server config/license:
- `sendPushNotifications` = `config.SendPushNotifications === 'true'`
- `enableAutoResponder` = `config.ExperimentalEnableAutomaticReplies === 'true'`
- `isEnterpriseReady` = `config.BuildEnterpriseReady === 'true'`
- `isEnterpriseOrSKUStarterFree` from license + build
- `isCollapsedThreadsEnabled` (CRT) from config + user preference
- `isCallsRingingEnabled` = Calls plugin ≥ 0.17.0 and ringing enabled on server (`#L49`)

Email section additionally reads `config.EnableEmailBatching`, `config.SendEmailNotifications` and the `notifications/email_interval` preference (`NS/email_notification_setting/index.ts#L18-L33`).

### 2.2 Section order (render)

`NS/user_settings_notifications.tsx#L1056-L1197`. Header "Notifications" (`user.settings.notifications.header`) with a "Learn more about notifications" link (`#L1084-L1115`; mobile header "Notification settings"). Then, in order:

| # | Section (collapsed title) | Visible when | Source |
|---|---|---|---|
| 1 | Desktop and mobile notifications | always (mobile parts need `SendPushNotifications`) | `#L1117-L1134` |
| 2 | Desktop notification sounds | always (call sounds need ringing) | `#L1136-L1150` |
| 3 | Email notifications | always (disabled text if server email off) | `#L1152-L1165` |
| 4 | Auto-follow threads on channel-wide mentions | always | `#L1167` |
| 5 | Keywords that trigger notifications | always | `#L1169` |
| 6 | Keywords that get highlighted (without notifications) | **editable here** if `!isEnterpriseOrSKUStarterFree && isEnterpriseReady` (`#L1170-L1175`) | |
| 7 | Reply notifications | only if **CRT disabled** (`#L1177-L1182`) | |
| 8 | Automatic direct message replies | only if `ExperimentalEnableAutomaticReplies` (`#L1183-L1188`) | |
| 9 | Keywords that get highlighted (disabled, Professional upsell) | placed **last** when `isEnterpriseOrSKUStarterFree && isEnterpriseReady` (`#L1190-L1196`) | |
| 10 | Troubleshooting notifications — "Send a test notification" | always (`SendTestNotificationNotice`, `#L1197`) | |

Section ids: `UserSettingsNotificationSections` (`mattermost/mattermost: webapp/channels/src/utils/constants.tsx#L1000-L1009`). Each section is a collapsed `SettingItem` row with Edit → expanded `SettingItemMax` with Save/Cancel. **All sections share one `handleSubmit`**, so saving any section writes the full `notify_props` object (§3).

### 2.3 Initial state defaults (client fallbacks)

`getDefaultStateFromProps` (`NS/user_settings_notifications.tsx#L81-L222`) when a key is absent: `desktop='mention'`, `desktop_threads='all'`, `push_threads='all'`, `email_threads='all'`, `desktop_sound='true'`, `calls_desktop_sound='true'`, `desktop_notification_sound='Bing'` (first key of the sound map, `#L88`), `calls_notification_sound='Calm'`, `comments='never'`, `email='true'`, `push='mention'`, `push_status='away'`, `auto_responder_active=false`, `auto_responder_message='Hello, I am out of office and unable to respond to messages.'`, `channel_mention_auto_follow_threads` true unless the value is `'false'` (`#L192`).

Server defaults for new users (`SetDefaultNotifications`, `server: public/model/user.go#L602-L617`): `email=true`, `push=mention`, `desktop=mention`, `desktop_sound=true`, `mention_keys=""`, `channel=true`, `push_status=online`, `comments=never`, `first_name=false`, `desktop_threads/email_threads/push_threads=all`, `channel_mention_auto_follow_threads=true`. **Note:** server `push_status` default is `online` but client fallback is `away`; the stored value is shown when present.

### 2.4 Section 1 — Desktop and mobile notifications

`NS/desktop_and_mobile_notification_setting/index.tsx`.
- Title `Desktop and mobile notifications` (`#L309-L333`); collapsed row adds a permission tag (`NotificationPermissionTitleTag`: "Not supported" / "Permission required").
- Expanded notice area: `NotificationPermissionSectionNotice` (browser/desktop permission states: "Browser notification permission was denied", "Desktop notifications permission was denied / required", "Browser notifications are disabled", "Browser notifications unsupported"; `notification_permission_section_notice/*`).
- Radio group, legend **"Send notifications for:"** (`#L111-L137`), options (`#L349-L369`): **"All new messages"** (`all`), **"Mentions, direct messages, and group messages"** (`mention`), **"Nothing"** (`none`). Writes `desktop`.
- Checkbox **"Notify me about replies to threads I'm following"** (`#L139-L157`) → `desktop_threads` (`all` if checked else `mention`). Visible only if CRT enabled **and** `desktop` is `mention` (`shouldShowDesktopThreadsSection`, `#L371-L381`).
- Only if `SendPushNotifications`: checkbox **"Use different settings for my mobile devices"** (`#L159-L177`, local state `desktopAndMobileSettingsDifferent`, not a `notify_props` key). When checked:
  - **"Send mobile notifications for:"** select, same three options → `push` (`#L179-L210`).
  - **"Notify me on mobile about replies to threads I'm following"** → `push_threads`, only with CRT and `push==='mention'` (`#L383-L401`).
- **"Trigger mobile notifications when I am:"** select (`#L232-L262`) → `push_status`: **"Online, away, or offline"** (`online`), **"Away or offline"** (`away`), **"Offline"** (`offline`) (`#L452-L473`). Hidden when effective push level is `none` (`shouldShowTriggerMobileNotificationsSection`, `#L428-L450`).
- If push is disabled server-side: "Mobile push notifications haven't been enabled by your system administrator." (`#L264-L280`).
- Collapsed summary text by desktop×push matrix (`getCollapsedText`, `#L488-L560`), e.g. "Mentions, direct messages, and group messages", "All new messages on desktop; never on mobile", default "Configure desktop and mobile settings".
- `desktopAndMobileSettingsDifferent` initial value from `areDesktopAndMobileSettingsDifferent` (`NS/user_settings_notifications.tsx#L1250-L1280`): different if any of the four values is missing/invalid, or `desktop != push`, or (CRT and `desktop_threads != push_threads`).
- Save mapping (`user_settings_notifications.tsx#L266-L272`): if "different" → `push`, `push_threads` from mobile state; else they are **copied from desktop** (`push=desktop`, `push_threads=desktop_threads`).

### 2.5 Section 2 — Desktop notification sounds

`NS/desktop_notification_sounds_setting/index.tsx`. Title "Desktop notification sounds" (`#L228-L252`).
- Checkbox **"Message notification sound"** (`#L117-L131`) → `desktop_sound` (`'true'|'false'`) + select (placeholder "Select a sound") → `desktop_notification_sound`, disabled when sound unchecked. Choosing a value plays a preview via `tryNotificationSound` (`#L96-L103`).
- Sound options: `Bing`, `Crackle`, `Down`, `Hello`, `Ripple`, `Upstairs` (`mattermost/mattermost: webapp/channels/src/utils/notification_sounds.tsx#L23-L42`); `default` is a sentinel meaning "use Bing" (§4.2).
- Only if `isCallsRingingEnabled` (`#L157-L200`): checkbox **"Incoming call sound"** → `calls_desktop_sound`; select → `calls_notification_sound` ∈ `Dynamic`, `Calm`, `Urgent`, `Cheerful` (`notification_sounds.tsx#L110-L117`); preview via `tryNotificationRing`.
- Collapsed summary (`getCollapsedText`, `#L264-L352`): `"{sound}" for messages, "{calls}" for calls`, `No sound for messages, "{calls}" for calls`, `"{sound}" for messages`, `No sound`, default "Configure desktop notification sounds".

### 2.6 Section 3 — Email notifications

`NS/email_notification_setting/email_notification_setting.tsx` (+ `index.ts`). Title "Email notifications".
- If `SendEmailNotifications` false: collapsed text "Email notifications are not enabled" and expanded "Email notifications have not been enabled by your System Administrator." (`#L220-L225`, `#L273-L295`).
- **With email batching** (`EnableEmailBatching`): radio options "As soon as you're away for 5 minutes" (30 s), "Every 15 minutes" (`Every {count} minutes`), "Every hour", "Never" (`#L304-L360`).
- **Without batching:** header "Send email notifications" with "On" / "Off" (`#L375-L410`); help "When enabled, email notifications are sent for mentions and direct messages when you are offline or away for more than 5 minutes." (`#L417`).
- With batching the help text is "Email notifications are sent for mentions and direct messages when you are offline or away for more than 5 minutes. If you choose to receive notifications every …" (`#L368`, truncated in my read).
- Checkbox **"Notify me about replies to threads I'm following"** → `email_threads` (`all`/`mention`), only with CRT and email enabled (`#L423-L441`).
- Interval constants (`utils/constants.tsx#L134-L138`): `email_interval` pref name; `INTERVAL_IMMEDIATE=30`, `FIFTEEN_MINUTES=900`, `HOUR=3600`, `NEVER=0` seconds. `getEmailInterval` normalizes the displayed value (`mattermost/mattermost: webapp/channels/src/packages/mattermost-redux/src/utils/notify_props.ts#L5-L30`): email off → 0; batching on and value invalid → 900; batching off and value invalid → 30; email enabled but pref 0 → 30.
- Reads `email` (`'true'|'false'`) and the **preference** `category=notifications, name=email_interval` (default `INTERVAL_NOT_SET`, `index.ts#L20-L25`).
- Save: if interval or enable flag changed, it first `savePreferences(userId, [{user_id, category:'notifications', name:'email_interval', value: String(seconds)}])` (`#L147-L165`), **then** calls the shared `onSubmit` (the notify_props patch). `email` is derived from the radio via `data-enable-email` (`#L124-L135`).

### 2.7 Section 4 — Auto-follow threads on channel-wide mentions

`NS/user_settings_notifications.tsx#L504-L586`. Title "Auto-follow threads on channel-wide mentions"; radios "On" / "Off"; help "When enabled, @channel, @all, and @here mentions auto-follow the thread. Disabling stops the auto-follow. Notifications may still trigger based on your keyword settings." Key `channel_mention_auto_follow_threads` (`'true'|'false'`, default on). Server side use: `server: channels/app/notification.go#L291` (channel-level `channel_auto_follow_threads` interplay).

### 2.8 Section 5 — Keywords that trigger notifications

`NS/user_settings_notifications.tsx#L588-L756`. Collapsed text: quoted list always starting with `"@{username}"` plus selected items (`#L728-L744`).
- Checkbox **`Your case-sensitive first name "{first_name}"`** — only rendered if `user.first_name` is non-empty (`#L597-L617`) → `first_name` `'true'|'false'`.
- Checkbox **`Your non case-sensitive username "{username}"`** (`#L619-L637`) → adds `username` to `mention_keys`.
- Checkbox **`Channel-wide mentions "@channel", "@all", "@here"`** (`#L639-L654`) → `channel`.
- Checkbox **"Other non case-sensitive words, press Tab or use commas to separate keywords:"** with a creatable multi-select (`#L656-L694`) → remaining entries of `mention_keys`. Whitespace is stripped from each key; Tab/comma/blur commits (`#L381-L447`).
- Extra info: `Notifications are triggered when someone sends a message that includes your username ("@{username}") or any of the options selected above.` (`#L696-L704`).
- Save (`#L281-L290`): `mention_keys = [username if checked] + custom keys` joined by `,`. On load, `@username`/`username` entries are filtered out of the custom list (`#L161-L178`).
- Server limits: ≤ 500 keys, ≤ 50 000 bytes, normalized lower-case (`server: public/model/user.go#L69-L72`, `#L469`, `#L585-L590`, `#L619-L645`).

### 2.9 Section 6 — Keywords that get highlighted (without notifications)

`NS/user_settings_notifications.tsx#L758-L889`. Title "Keywords that get highlighted (without notifications)"; label "Enter non case-sensitive keywords, press Tab or use commas to separate them:"; help "These keywords will be shown to you with a highlight when anyone sends a message that includes them." Key `highlight_keys` (comma-joined, `#L292-L298`). Collapsed value "None" when empty. Without a Professional+ license (and `BuildEnterpriseReady`) the Edit button is replaced by a disabled upsell ("Professional feature", "Highlight keywords without notifications with Mattermost Professional", `#L823-L880`) and the section is moved to the bottom. On Team Edition (`!BuildEnterpriseReady`) it is not shown at all.

### 2.10 Section 7 — Reply notifications (CRT off only)

`NS/user_settings_notifications.tsx#L891-L1010`. Title "Reply notifications"; help "In addition to notifications for when you're mentioned, select if you would like to receive notifications on reply threads." Key `comments` radios: `any` "Trigger notifications on messages in reply threads that I start or participate in"; `root` "Trigger notifications on messages in threads that I start"; `never` "Do not trigger notifications on messages in reply threads unless I'm mentioned". With CRT enabled, thread notifications are controlled by `*_threads` keys instead (server uses `CommentsNotifyCRT`, `server: channels/app/notification.go#L680`).

### 2.11 Section 8 — Automatic direct message replies

`NS/user_settings_notifications.tsx#L1012-L1054` + `NS/manage_auto_responder/manage_auto_responder.tsx`. Title "Automatic direct message replies"; collapsed "Enabled" / "Disabled". Checkbox "Enabled" → `auto_responder_active` (`'true'|'false'`), textarea (placeholder "Message") → `auto_responder_message` (empty falls back to the default text at save, `#L274-L279`). Hint (`manage_auto_responder.tsx#L96-L99`): "Set a custom message that will be automatically sent in response to Direct Messages. Mentions in Public and Private Channels will not trigger the automated reply. Enabling Automatic Replies sets your status to Out of Office and disables email and push notifications."

### 2.12 Section 10 — Troubleshooting

`NS/send_test_notification_notice.tsx`: title "Troubleshooting notifications", body "Not receiving notifications? Start by sending a test notification to all your devices …", button "Send a test notification" (states "Sending a test notification", "Test notification sent", "Error sending test notification"), link "Troubleshooting docs" (`https://mattermost.com/pl/troubleshoot-notifications`). `sendTestNotification()` call at `#L34`. The exact REST path was not read (see Open Questions).

---

## 3. How Saving Works

- **Single patch for everything except email interval.** `handleSubmit` (`NS/user_settings_notifications.tsx#L248-L325`) clones `user.notify_props`, overwrites these keys from state — `email`, `desktop_sound`, `calls_desktop_sound`, `desktop_notification_sound`, `calls_notification_sound`, `desktop`, `desktop_threads`, `email_threads`, `push_status`, `comments`, `auto_responder_active`, `auto_responder_message`, `first_name`, `channel`, `channel_mention_auto_follow_threads`, `push`, `push_threads`, `mention_keys`, `highlight_keys` — and sends `updateMe({notify_props: data})`.
- `updateMe` → `Client4.patchMe` → **`PUT /api/v4/users/me/patch`** with body `{"notify_props": {…full map…}}` (`mattermost-redux/src/actions/users.ts#L957-L963`; `webapp/platform/client/src/client4.ts#L687-L692`). Admin mode instead uses `patchUser` → `PUT /api/v4/users/{id}/patch` (`client4.ts#L694-L698`).
- **The server replaces the whole map**: `UserPatch.NotifyProps` assigned directly (`server: public/model/user.go#L724-L725`). Our client must always send the **complete merged map** (read-modify-write) or it will drop unknown keys such as `calls_mobile_*`.
- **Email interval** is separate: `PUT /api/v4/users/{user_id}/preferences` with `[{user_id, category:"notifications", name:"email_interval", value:"<seconds>"}]` (`client4.ts#L3154-L3157`; `NS/email_notification_setting/email_notification_setting.tsx#L147-L165`). The email section's submit runs this first, then the shared patch.
- Booleans in notify_props are **strings** (`"true"`/`"false"`). `desktop_sound`: user-level `'default'|'true'|'false'` (`webapp/platform/types/src/users.ts#L11-L34` is the canonical type listing all keys).
- On success the server pushes `user_updated` and the webapp stores the returned user. After a successful patch it collapses the section and resets state from props (`#L317-L319`).

---

## 4. Runtime Behaviour

### 4.1 Pipeline

1. Server evaluates the post and emits a websocket `posted` event containing `mentions` (JSON list of user ids) and, with CRT, `followers` (`server: channels/app/notification.go#L186-L203`, `#L254-L360`). The server also independently sends **push** and **email** (`notification_push.go#L687-L800`, `notification.go#L1238-L1239`).
2. The webapp `new_post` handler calls `sendDesktopNotification(post, msgProps)` (`webapp/channels/src/actions/new_post.ts#L85`; also persistent notifications at `actions/websocket_actions.ts#L2693`).
3. `shouldSkipNotification` returns a `{status:'not_sent', reason}` or nothing; then title/body, sound, plugin hooks, and `notifyMe`.

### 4.2 `shouldSkipNotification` — exact order

`mattermost/mattermost: webapp/channels/src/actions/notification_actions.tsx#L253-L424`:
1. Own post (unless `from_webhook`): `own_post` (`#L263-L266`).
2. System message that isn't "you were added": `system_message`.
3. `isNotificationSuppressed(post)`: `silent_notification`.
4. No channel membership: `no_member` (error).
5. `post.props.force_notification` (`skipChecks`) short-circuits **all** remaining checks (`#L280-L282`).
6. **Muted channel** (`mark_unread === 'mention'`): `channel_muted` (`#L284-L286`).
7. **User status** `dnd` or `ooo`: `user_status` (`#L288-L291`). Only DND/OOO are checked; `away`/`offline` still notify.
8. **Level resolution** (`#L304-L313`): `notifyLevel = member.notify_props.desktop`; if `default`/unset use `user.notify_props.desktop` (fallback `all`). Group-message special case: GM + channel `default` + user `mention` ⇒ treated as `all`.
9. `none` ⇒ `notify_level_none`.
10. **GM + `mention`**: client-side text matching over the message plus attachment text/fields (`#L317-L405`): `getAllUserMentionKeys` (user keys + group keys), respects `ignore_channel_mentions` (`on`, or `default` with user `channel==='false'`) by dropping `@all/@here/@channel`; case-insensitive unless `caseSensitive` (first name); regex `(^|\W)(key)(\b|_+\b)`, or substring for CJK/Russian (`cjkrPattern`). No match ⇒ `not_explicitly_mentioned`.
11. Else if level `mention`, user id not in `msgProps.mentions`, and channel is not a DM ⇒ `not_mentioned` (`#L407-L409`). DMs always pass at `mention`.
12. CRT reply at level `all` and not in `followers` ⇒ `not_following_thread` (`#L410-L412`).
13. **Focus** (`#L414-L423`): if `state.views.browser.focused` — CRT reply and that thread is open ⇒ `thread_is_open`; non-reply and current channel equals post channel ⇒ `channel_is_open`. Else if a focused popout (desktop) window shows the thread/channel, same two reasons.

Mention keys come from `getCurrentUserMentionKeys` (`mattermost-redux/src/selectors/entities/users.ts#L203-L238`): `mention_keys` split on `,`; first name (case-sensitive) if `first_name==='true'`; `@channel/@all/@here` if `channel==='true'`; and `@{username}` always.

### 4.3 Sound selection and playback

- Enabled? `isDesktopSoundEnabled(member, user)` (`notification_actions.tsx#L63-L84`): channel `desktop_sound` `on`/`off` wins; `default` or unset falls to user `desktop_sound==='true'` (absent ⇒ true).
- Which sound? `getDesktopNotificationSound` (`#L91-L104`): channel `desktop_notification_sound` unless `default`; else user value unless `default`; else **`Bing`**.
- `args.silent = !desktopSoundEnabled` (`#L148`) passed to the OS notification.
- **Browser:** `showNotification` uses the Web Notification API with `silent`; the app plays the sound itself with `ding(soundName)` rate-limited to once per 3 s (`utils/notification_sounds.tsx#L170-L178`), only when `!isDesktopApp() && !isMobile()` (`notification_actions.tsx#L168-L171`).
- **Desktop app:** webapp does **not** play it. `notifyMe` sends `desktopAPI.sendNotification(title, body, channelId, teamId, url, silent, soundName)` (`notification_actions.tsx#L427-L435`; `utils/desktop_api.ts#L230-L240`). Main process (`mattermost/desktop: src/main/notifications/index.ts#L51-L152`, `Mention.ts#L24-L53`): builds an Electron `Notification` titled `"{serverName}: {title}"`; if a custom sound applies (`!silent && soundName !== 'None'`) it sets `silent: true` on the OS toast and instead sends `PLAY_SOUND` to the renderer, which plays an MP3 with a **3 s** throttle (`src/renderer/notificationSounds.ts#L25-L34`, `MainPage.tsx#L255-L257`). Desktop renderer's map has `Bing, Crackle, Down, Hello, Ripple, Upstairs` plus `Ding` (Win7 default) (`notificationSounds.ts#L12-L21`). Sound and flash are **skipped if OS DND is on** (`index.ts#L141-L148`).

### 4.4 Desktop main-process gates (`displayMention`)

`mattermost/desktop: src/main/notifications/index.ts#L51-L152`, in order: `Notification.isSupported()`; **OS DND** (`getDoNotDisturb`, `#L303-L336`: Windows `dnd-windows.ts`, Linux `dnd-linux.ts`, macOS `macos-notification-state` with 1 s timeout, disabled in dev) — suppress entirely except on macOS, where the OS applies Focus (`#L338-L343`); view/server lookup; `viewManager.isPrimaryView` (only primary views notify); Electron permission via `PermissionsManager`. Click: `MainWindow.show()`, `TabManager.switchToTab`, `webcontents.send(NOTIFICATION_CLICKED, channelId, teamId, url)` (`#L96-L110`). On Windows, a newer notification closes the previous one for the same `team:channel` (`#L130-L139`). Result statuses returned to the webapp are `success` / `not_sent` / `error` with reasons.

### 4.5 Badges, tray, flashing

See §1.1: webapp computes `isUnread`/`mentionCount` (CRT-aware unread selector, `channels.ts getUnreadStatus#L613`) → desktop `AppState` → `badge.ts` (Dock/taskbar overlay/Linux badge count) and `tray.ts` (normal/unread/mention icon + tooltip: "You have been mentioned", "You have unread channels"). Channel mute and `mark_unread` affect the counts upstream, in the webapp. Flash/bounce is only triggered with a shown mention (or download/upgrade) notification, not by badge changes.

### 4.6 Server-side counterpart (summary)

Server decides **who is in `mentions`** and push/email. Desktop level logic on the server for CRT: `shouldUserNotifyCRT` / `shouldChannelMemberNotifyCRT` (`server: channels/app/notification.go#L1743-L1800`): desktop notifies if `desktop != none` and (mentioned or `desktop_threads==all` or `desktop==all`); channel-level `default` defers to the user. Push is blocked for `dnd`/`ooo` and honors `push_status` (`notification_push.go#L782-L800`); email is only sent when status is not `online`/`dnd` (`notification.go#L1238-L1239`) and respects the `email_interval` preference.

---

## 5. Per-Channel Notification Preferences (brief)

- Data: `ChannelMember.notify_props` (`server: public/model/channel_member.go#L65`, defaults `GetDefaultChannelNotifyProps#L302-L310`): `desktop`, `push`, `email` (`default|all|mention|none`; email `default|true|false` per API doc), `mark_unread` (`all|mention`; `mention` = **muted**, `#L267-L277`), `ignore_channel_mentions` (`default|off|on`), `channel_auto_follow_threads` (`off|on`); webapp type adds `desktop_threads`, `push_threads`, `desktop_sound` (`default|on|off`), `desktop_notification_sound` (`webapp/platform/types/src/channels.ts#L22-L33`).
- Update endpoint: **`PUT /api/v4/channels/{channel_id}/members/{user_id}/notify_props`** (`server: channels/api4/channel.go#L145`, handler `#L2628-L2660`). The OpenAPI doc says "Only the provided fields are updated" (`api/v4/source/channels.yaml#L1987-L2000`) and lists `email, push, desktop, mark_unread` (`api/v4/source/definitions.yaml#L3385-L3405`). Permission: self or `edit_other_users`. Validation: `IsChannelMemberNotifyPropsValid` (`channel_member.go#L210-L250`).
- Webapp: `Client4.updateChannelNotifyProps` (`client4.ts#L1933-L1938`) body includes `user_id`, `channel_id` plus props; modal at `webapp/channels/src/components/channel_notifications_modal/` — "Mute channel", "Ignore mentions for @channel, @here and @all", "Notify me about…", "Thread reply notifications", "Message notification sounds", "Use the same notification settings as desktop", "Automatically follow threads in this channel".
- Our client already models only `mark_unread` (§6).

---

## 6. Implementation Notes for the Rust/GPUI Client

### 6.1 Current state

- `src/settings.rs`: `UserSettingsTab` has only `Display`, `Sidebar`, `Advanced` (`src/settings.rs#L51-L56`); section enums and draft/save patterns (`DisplaySection`, `PendingSettingsSave`, `PreferenceBackupEntry`, `#L59-L90`, `#L965-L1052`) are the pattern to follow. No Notifications tab.
- `src/mattermost.rs`: `MattermostUser` has **no `notify_props`** (`#L72-L94`); `ChannelNotifyProps` has only `mark_unread` (`#L257-L261`) and is used for mute detection (`#L1796`). Existing calls: `fetch_current_user` (`GET /api/v4/users/me`, `#L1014`), `patch_current_user_timezone` (`PUT /api/v4/users/me/patch`, `#L1023-L1031`), `save_preferences` (`PUT /api/v4/users/me/preferences`, `#L1033-L1039`), `fetch_preferences`, `fetch_user_statuses`, `is_crt_enabled` (`#L1734`). No notification display, sound, or mention matching exists (grep for "notif" finds only `persistent_notifications` and the System Messages help text).
- No prior doc covers notifications (`docs/research/` has display, sidebar, advanced).

### 6.2 Gaps

1. Model: `MattermostUser.notify_props: HashMap<String,String>` (preserve unknown keys!) and a typed view; `ChannelNotifyProps` needs `desktop`, `push`, `email`, `desktop_sound`, `desktop_notification_sound`, `desktop_threads`, `push_threads`, `ignore_channel_mentions`, `channel_auto_follow_threads` (all `#[serde(default)]`).
2. Patch: generic `PUT /api/v4/users/me/patch` for `notify_props` (current `PatchUserTimezoneRequest` only sends timezone, `#L1019-L1031`); must send the full merged map.
3. Email interval via existing `save_preferences` (`notifications/email_interval`), needs read via existing preferences fetch.
4. Server config: need `SendPushNotifications`, `SendEmailNotifications`, `EnableEmailBatching`, `ExperimentalEnableAutomaticReplies`, `BuildEnterpriseReady`, plus license (`GET /api/v4/config/client?format=old`, `GET /api/v4/license/client?format=old`) — verify whether the client already loads these.
5. Runtime: `posted` websocket event parsing for `mentions`/`followers`; own status tracking (DND/OOO); focus/active channel/thread tracking; mention-key matching; OS notifications; sound playback; badge/tray/flash.
6. Per-channel overrides UI + `PUT .../notify_props`.

### 6.3 API calls needed

| Purpose | Call |
|---|---|
| Load user + notify_props | `GET /api/v4/users/me` |
| Save tab | `PUT /api/v4/users/me/patch` `{"notify_props": {...full map...}}` |
| Email interval | `PUT /api/v4/users/{me}/preferences` `[{category:"notifications",name:"email_interval",value:"<sec>"}]`; read via `GET /api/v4/users/me/preferences` |
| Server flags | `GET /api/v4/config/client?format=old`, `GET /api/v4/license/client?format=old` |
| Channel overrides | `PUT /api/v4/channels/{cid}/members/{uid}/notify_props` (partial body); `GET /api/v4/channels/{cid}/members/me` |
| Test notification | `sendTestNotification` endpoint — path not verified |
| Status (DND/OOO) | existing `fetch_user_statuses`; `PUT /api/v4/users/{id}/status` to set DND |

### 6.4 Suggested slice order

1. **Model plumbing** — `notify_props` map on `MattermostUser`, richer `ChannelNotifyProps`, serde tests; generic `patch_current_user_notify_props` with read-modify-write.
2. **Runtime decision function** (pure, unit-tested): port `shouldSkipNotification` (§4.2), `isDesktopSoundEnabled`, `getDesktopNotificationSound`, mention-key builder. Highest value, no UI.
3. **OS notification + in-app sound** for `posted` events (desktop-style: `"{server}: {title}"`, click → navigate; 3 s sound throttle; bundled MP3s from desktop assets — check license of reuse).
4. **Notifications tab shell** + Section 1 (desktop level + CRT thread checkbox; hide mobile bits until server flags loaded) + Section 2 (sounds, with preview).
5. **Keywords** (first name, username, channel-wide, custom) and **Auto-follow** section.
6. **Email** section (config flags + `email_interval` preference).
7. **Reply notifications** (non-CRT only) and **Automatic replies** (flag-gated).
8. **Channel-level overrides** (mute exists; add desktop level, sound, ignore @channel).
9. **Shell integration**: unread/mention badge, tray, flash (separate from server prefs; platform-specific, mirrors desktop's `showUnreadBadge`/`flashWindow` — Linux defaults flash off, badge setting not shown).
10. Optional: highlight keywords (licensed), push-related UI (needs `SendPushNotifications` and is irrelevant to a desktop client but must be preserved on save), calls sounds (only with Calls plugin), test notification.

> [!WARNING]
> Even if the UI hides push/mobile controls, saving must preserve `push`, `push_threads`, `push_status`, `calls_mobile_*`, and any unknown keys, or the `/patch` replacement will wipe them.

---

## Open Questions / Uncertainties

- **docs.mattermost.com** content could not be extracted (JS-rendered), so end-user-facing wording was taken from source only.
- The **test-notification REST endpoint** path (`sendTestNotification`) was not read.
- The exact tail of the batching-enabled email help sentence (`email_notification_setting.tsx#L368`) was truncated in output; the first sentence is verified.
- Whether Electron clears flash on focus on all platforms is inferred (no `flashFrame(false)` in `src/`).
- Server `push_status` default (`online`) vs client fallback (`away`) differ; confirm which a fresh account shows.
- Line ranges for some large blocks (e.g. `email_notification_setting.tsx` sub-ranges, `desktop_and_mobile_notification_setting/index.tsx` sub-ranges) were taken from grep/partial reads and may be off by a few lines.
- Server-side `posted` payload field names (`mentions`, `followers`) are cited from the webapp consumer, not from `server/` websocket emit code.
