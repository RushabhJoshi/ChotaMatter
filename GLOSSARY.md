# ChotaMatter

A native desktop client for Mattermost **Servers**.

## Language

### Servers & Teams

**Server**:
A configured Mattermost deployment tracked by the client with its own display name, URL, ordering, and local sign-in session.
_Avoid_: Workspace, instance, account, server profile

**Team**:
An organizational space inside a **Server** that groups channels and members.
_Avoid_: Workspace, server, organization

**Server Switcher**:
The top-bar control and dropdown list used to switch the active **Server**, inspect per-server unread or mention badges, reorder **Servers**, and open server management actions.
_Avoid_: Workspace switcher, server menu, account switcher

**Server Remote Info**:
Unauthenticated metadata fetched from a **Server** (such as server version, site name, and canonical site URL) used for onboarding validation and version compatibility checks.
_Avoid_: Server config, server details, remote metadata

**Server Runtime**:
The multi-server coordinator that owns configured **Servers**, active and background connections, unread synchronization, and switching state behind a single interface.
_Avoid_: Server manager, background runtime, workspace manager

### Tabs & Popout Windows

**View**:
A logical display surface belonging to a **Server** — either a **Tab** inside the **Main Window** or a **Popout Window** — counted toward the global view limit.
_Avoid_: WebView, WebContentsView, pane, panel

**Tab**:
An independent navigation **View** inside a **Server** that maintains its own active **Team**, selected channel, and **Right-Hand Sidebar** state while sharing the **Server**'s session.
_Avoid_: Channel tab, view tab, browser tab

**Primary Tab**:
The default **Tab** that every **Server** keeps open; a **Server** always has exactly one.
_Avoid_: Main tab, root tab, default view

**Tab Bar**:
The strip inside the top title bar showing the active **Server**'s **Tabs** and the control to open a new **Tab**.
_Avoid_: Tab strip, workspace tabs

**Main Window**:
The primary native application window hosting the **Server Switcher**, **Tab Bar**, active **Tab**, and **Right-Hand Sidebar**, as distinct from a **Popout Window**.
_Avoid_: Primary window, root window, shell window

**Popout Window**:
A separate native window hosting a focused **View** from a **Server**, kept live-synced with the **Main Window**.
_Avoid_: Detached window, secondary window, floating window

### Settings

**User Settings**:
The server-synced settings interface opened from the global navigation bar cog icon, allowing a user to configure personal preferences and profile fields across sessions.
_Avoid_: App settings, desktop settings, preferences dialog

**Desktop Settings**:
Local, machine-only client configuration (such as window chrome, **System Tray** behavior, **App Badge**, and taskbar flashing or Dock bouncing) that is not synchronized to the Mattermost server and lives outside **User Settings**.
_Avoid_: User settings, server settings

**Data Directory**:
The local folder on disk that scopes one running client instance's **Desktop Settings**, configured **Servers**, **Main Window** geometry, and isolated session credentials.
_Avoid_: User data dir, profile folder, config dir

**Display Settings**:
The section inside **User Settings** that controls visual appearance, message and channel layout, timestamps, and interaction behavior.
_Avoid_: Appearance settings, UI settings

**Sidebar Settings**:
The section inside **User Settings** that controls channel sidebar unread grouping and Direct Message visibility limits.
_Avoid_: Channel list settings, navigation settings

**Advanced Settings**:
The section inside **User Settings** that controls composer send shortcuts, post formatting, join/leave message visibility, unread scroll position, and account deactivation.
_Avoid_: Power user settings, developer settings, desktop advanced settings

**Notification Settings**:
The section inside **User Settings** that controls when and how the user is notified about new messages on desktop, on mobile, and by email.
_Avoid_: Alert settings, notify props, Desktop Settings

**Notification Level**:
How much activity triggers a notification: all new messages; mentions, direct messages, and group messages; or nothing.
_Avoid_: Notify mode, alert level

**Mention Keywords**:
Words that, when they appear in a message, count as mentioning the user and trigger a notification.
_Avoid_: Trigger words, alert keywords

**Highlight Keywords**:
Words that are visually highlighted in messages without triggering a notification.
_Avoid_: Mention Keywords, watch words

**Channel Notification Preferences**:
Per-channel overrides of **Notification Settings** for a single channel.
_Avoid_: Channel settings, channel notify props

**Muted Channel**:
A channel whose **Channel Notification Preferences** silence its notifications and unread emphasis except for mentions.
_Avoid_: Silenced channel, hidden channel

**Server Client Config**:
The server-published configuration and license flags that determine which **User Settings** options are available, locked by administrators, or given server-defined defaults.
_Avoid_: System settings, feature flags

### Sidebar

**Unreads Category**:
The server-synced virtual section pinned at the top of the channel sidebar that gathers all unread channels and Direct Messages when unread grouping is enabled in **Sidebar Settings**.
_Avoid_: Unread filter, unread section, unread group

**Unread Filter**:
The client-local sidebar toggle that temporarily hides read channels when the **Unreads Category** is turned off.
_Avoid_: Unreads category, unread mode

### Right-Hand Sidebar

**Right-Hand Sidebar**:
The collapsible panel on the right side of the **Main Window** that shows one contextual view at a time: search results, **Recent Mentions**, **Saved Messages**, or a thread.
_Avoid_: Search drawer, thread drawer, RHS panel

**Recent Mentions**:
The **Right-Hand Sidebar** view listing messages that mention the user via their username, enabled first name, or **Mention Keywords**, excluding channel-wide `@channel`, `@all`, and `@here` broadcasts.
_Avoid_: Mentions tab, `@` filter, trigger word results

**Saved Messages**:
The **Right-Hand Sidebar** view listing messages the user has bookmarked for later reference, synced per user across sessions.
_Avoid_: Flagged posts, bookmarks, starred messages

### Account & Presence

**Account Menu**:
The popover menu opened from the user's avatar in the top-right global navigation bar for **Presence Status**, **Custom Status**, **Profile**, and signing out.
_Avoid_: Profile dropdown, user menu

**Profile**:
The modal for viewing and editing a user's own identity and security details, separate from **User Settings**.
_Avoid_: Account settings, user settings

**Presence Status**:
The user's availability state (`Online`, `Away`, `Do Not Disturb`, `Offline`, or `Out of Office`) shown on their avatar and synced across the **Server**.
_Avoid_: Availability, online status

**Custom Status**:
An optional user-authored emoji and short text message with an optional expiration time, displayed alongside their name and **Presence Status**.
_Avoid_: Status message, bio

### Desktop Shell

**System Tray**:
The OS notification-area or macOS menu-bar status icon reflecting aggregate mention, unread, or expired-session state across configured **Servers**, with a context menu for switching **Servers**, opening **Desktop Settings**, and quitting.
_Avoid_: Notification area icon, status bar icon, taskbar icon

**App Badge**:
The OS-level unread, mention-count, or expired-session indicator shown on the application's Dock icon, taskbar button, or launcher entry, distinct from in-app badges inside the **Server Switcher** or channel sidebar.
_Avoid_: Dock badge, taskbar badge, launcher counter, unread dot

**Application Menu**:
The top-level command menu (`File`, `Edit`, `View`, `Window`, `Help`, plus the macOS app menu) exposed in the native menu bar on macOS and via the title-bar menu or `Alt`-toggled menu bar on Windows and Linux.
_Avoid_: Main menu, burger menu, three-dot menu, top menu
