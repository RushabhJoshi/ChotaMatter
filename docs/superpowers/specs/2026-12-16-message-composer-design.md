# Message Composer Component Design

**Date:** 2026-12-16
**Reference:** [Mattermost Webapp](https://github.com/mattermost/mattermost/tree/master/webapp) (`advanced_text_editor`, formatting bar, message priority, emoji/GIF picker, file attachments)

## Overview

Add a reusable Mattermost-style message composer component (`src/composer.rs`) rendered in both the main channel chat pane and the right-hand thread reply panel (`src/chat.rs`), wired to real Mattermost REST API endpoints (`src/mattermost.rs`) and `LoginApp` (`src/main.rs`).

## Architecture & Module Boundaries

- **`src/composer.rs`** (new):
  - `ComposerTarget`: `Channel { channel_id: String }` or `Thread { channel_id: String, root_id: String }`.
  - `ComposerState`: holds `input: Entity<InputState>`, `show_formatting: bool`, `priority: MessagePriorityState`, `attachments: Vec<PendingAttachment>`, `active_popover: Option<ComposerPopover>`, `emoji_query: Entity<InputState>`, `gif_query: Entity<InputState>`, `gif_url_input: Entity<InputState>`, `gif_results: Vec<GifItem>`, `gif_loading: bool`, `is_sending: bool`, and `error: Option<String>`.
  - `ComposerDraft`: serializable/in-memory snapshot (`text`, `priority`, `attachments`, `show_formatting`) stored in `LoginApp::composer_drafts: HashMap<String, ComposerDraft>` keyed by `channel_id` or `thread:{root_id}` so switching channels/threads preserves unsent drafts.
  - `render_composer(...)`: stateless render helper matching the existing `sidebar.rs` / `chat.rs` pattern, taking `&LoginApp`, `&ComposerState`, `ComposerTarget`, placeholder label, and `&mut Context<LoginApp>`.
- **`src/mattermost.rs`**:
  - Models & endpoints for `CreatePostRequest`, `PostPriorityMetadata`, `FileUploadResponse`, `CustomEmoji`, `upload_file`, `create_post`, and `fetch_custom_emojis`.
- **`src/chat.rs`**:
  - Renders `render_composer` at the bottom of `main_pane` (channel target) and at the bottom of `render_thread_panel` (thread target).
  - Renders `Important` / `Urgent` priority badges on timeline and thread posts when `post.metadata.priority` is present.
- **`src/main.rs`**:
  - Owns `channel_composer: ComposerState`, `thread_composer: ComposerState`, `composer_drafts`, `custom_emojis: Vec<CustomEmoji>`, and global/composer key bindings (`Ctrl+Alt+T` to toggle formatting, `Escape` to dismiss popovers).

## Features & Behavior

### 1. Markdown Formatting & Toggle (`Ctrl+Alt+T`)
- Formatting toolbar visibility is controlled by `show_formatting` (default `true` or toggled via the `Aa` button and `Ctrl+Alt+T`).
- Toolbar actions:
  - **Bold:** `**text**`
  - **Italic:** `*text*`
  - **Strikethrough:** `~~text~~`
  - **Heading:** `### ` line prefix toggle
  - **Code:** `` `code` `` for single-line / empty selection, ` ```\ncode\n``` ` for multi-line selection
  - **Link:** `[text](url)` (uses selected text as `text` if non-empty)
  - **Bulleted list:** `- ` line prefix toggle
  - **Numbered list:** `1. ` line prefix toggle
  - **Quote:** `> ` line prefix toggle
- Pure formatting helper functions compute `(new_text, selection_range)` from `(text, selection, action)` so all formatting behavior is unit-tested independently of GPUI window state.

### 2. Message Priority
- `MessagePriorityLevel`: `Standard`, `Important`, `Urgent`.
- `MessagePriorityState`: `{ level, requested_ack: bool, persistent_notifications: bool }`.
- Priority popover lets the user pick `Standard`, `Important`, or `Urgent`, plus `Request acknowledgement` (when Important/Urgent) and `Send persistent notifications` (when Urgent).
- When `level != Standard`, a dismissible priority pill badge renders in the composer's top status strip.
- On send, `metadata.priority` is attached to `CreatePostRequest`.

### 3. File Attachments (`POST /api/v4/files`)
- Paperclip button opens the native file picker via `cx.prompt_for_paths` (`files: true, directories: false, multiple: true`).
- Each selected file is appended as `PendingAttachment { local_id, filename, size_bytes, status: Uploading | Uploaded { file_id, info } | Failed { error } }`.
- Uploads run concurrently on background threads using `multipart/form-data` against `POST /api/v4/files?channel_id=<id>`.
- Chips render above the input with filename, human-readable size, upload status, and `×` remove button.

### 4. Emoji / GIF Picker
- Popover anchored above the composer with two tabs: **Emoji** and **GIFs**.
- **Emoji tab:** Search box (`emoji_query`) + categorized Unicode emojis (Smileys, Gestures, Hearts, Objects, Symbols) + custom server emojis loaded from `GET /api/v4/emoji`. Clicking inserts the emoji (or `:name:` for custom emojis) at the current cursor position.
- **GIFs tab:** Search box (`gif_query`) + quick-insert GIF URL input (`gif_url_input` + Insert button) + curated built-in GIF presets. When `GIPHY_API_KEY` is present in the environment, searches/loads trending GIFs from Giphy's REST API asynchronously. Clicking a GIF inserts `![title](url)` into the composer.

### 5. Send Flow & Error Handling (`POST /api/v4/posts`)
- Send is triggered by clicking the Send button or pressing `Enter` (while `Shift+Enter` inserts a newline).
- Send is disabled if `is_sending`, if any attachment is still `Uploading`, or if both trimmed text is empty and no `Uploaded` attachments exist.
- On success: clears active composer state and its saved draft, merges the returned `Post` into `app.chat_caches[channel_id]` (and `app.active_thread` for thread replies), rebuilds `app.active_timeline`, and scrolls to the latest message.
- On failure: preserves text, priority, and uploaded files, sets `composer.error`, and renders an inline error banner with a dismiss/retry path.

## Testing & Verification

- Unit tests in `src/composer.rs`: markdown formatting transformations, cursor/selection range calculations, emoji/GIF search filtering, and draft state helpers.
- Unit tests in `src/mattermost.rs`: `CreatePostRequest` serialization (channel post, thread reply with `root_id`, `file_ids`, and `metadata.priority`) and file-upload / custom-emoji response deserialization.
- Verification commands: `cargo fmt --check`, `cargo check`, `cargo test`.
