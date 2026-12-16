# Message Composer Implementation Plan

> **For agentic workers:** Implement task-by-task following TDD and `AGENTS.md` conventions (`cargo fmt --check`, `cargo check`, `cargo test`).

**Goal:** Build a reusable Mattermost-style message composer (`src/composer.rs`) with markdown formatting, `Ctrl+Alt+T` formatting toggle, message priority selector, file attachments, emoji/GIF picker, and send button, wired to `src/mattermost.rs`, `src/chat.rs`, and `src/main.rs`.

**Architecture:** `src/composer.rs` owns `ComposerState`, `ComposerTarget`, `ComposerDraft`, pure markdown formatting helpers, emoji/GIF catalog + search, and `render_composer(...)`. `src/mattermost.rs` provides `create_post`, `upload_file`, `fetch_custom_emojis`, and `PostPriorityMetadata`. `LoginApp` in `src/main.rs` owns `channel_composer`, `thread_composer`, `composer_drafts`, and async upload/send/Giphy handlers. `src/chat.rs` renders the composer in both the main channel pane and the thread panel, plus priority badges on posts.

**Tech Stack:** Rust 2024, GPUI Kit (`gpui_kit::component::input::{Textarea, TextareaState, Input, InputState}`), `ureq`, `serde`/`serde_json`.

**Spec:** `docs/superpowers/specs/2026-12-16-message-composer-design.md`

---

### Task 1: Mattermost APIs (`src/mattermost.rs`)
- Add `PostPriorityMetadata` (`priority`, `requested_ack`, `persistent_notifications`) to `PostMetadata` (with `#[serde(default)]`).
- Add `CreatePostRequest`, `FileUploadResponse`, `CustomEmoji`.
- Implement `create_post(session, req) -> Result<Post, String>` (`POST /api/v4/posts`).
- Implement `upload_file(session, channel_id, filename, bytes) -> Result<FileInfo, String>` (`POST /api/v4/files?channel_id=...` multipart/form-data).
- Implement `fetch_custom_emojis(session) -> Result<Vec<CustomEmoji>, String>` (`GET /api/v4/emoji?page=0&per_page=100`).
- Add unit tests for `CreatePostRequest` serialization (with `root_id`, `file_ids`, `metadata.priority`), `FileUploadResponse` parsing, and `CustomEmoji` parsing.

### Task 2: Composer State & Pure Logic (`src/composer.rs`)
- Define `ComposerTarget`, `MessagePriorityLevel`, `MessagePriorityState`, `PendingAttachment`, `AttachmentStatus`, `ComposerPopover`, `PickerTab`, `GifItem`, `EmojiEntry`, `ComposerDraft`, and `ComposerState`.
- Implement pure markdown formatting engine `apply_markdown_format(text: &str, range: Range<usize>, action: FormatAction) -> (String, Range<usize>)` for Bold, Italic, Strikethrough, Heading, Code (inline & fenced block), Link, BulletedList, NumberedList, and Quote.
- Implement curated emoji catalog + search filter, curated GIF presets + search filter, and optional Giphy search (`search_giphy(query)` using `GIPHY_API_KEY`).
- Add unit tests for every `FormatAction`, cursor/selection math, emoji/GIF filtering, and draft snapshots.

### Task 3: Composer UI Rendering (`src/composer.rs`)
- Implement `render_composer(app, state, target, placeholder, cx) -> AnyElement`:
  - Top status strip: priority pill badge (Important/Urgent + Ack + reset `×`), pending attachment chips (uploading/uploaded/failed + remove `×`), inline error banner.
  - Collapsible markdown formatting toolbar (`show_formatting`, toggled by `Aa` button or `Ctrl+Alt+T`).
  - Multi-line auto-growing `Textarea` (`Textarea::new(&state.input).appearance(false).bordered(false)`).
  - Bottom action bar: `Aa` toggle, attach file (paperclip), emoji/GIF picker (smile), message priority (alert/flag), and primary Send button.
  - Anchored popovers: `render_priority_popover` and `render_emoji_gif_popover` (Emoji tab + GIFs tab with URL insert).

### Task 4: App & Chat Integration (`src/main.rs`, `src/chat.rs`)
- Add `mod composer;` in `src/main.rs`, add `channel_composer`, `thread_composer`, `composer_drafts`, `custom_emojis` to `LoginApp`.
- Handle `Ctrl+Alt+T` (toggle formatting), `Enter` to send / `Shift+Enter` for newline, `Escape` to close popovers.
- Implement draft save/restore when switching channels or opening/closing threads.
- Implement `pick_and_upload_files` (`cx.prompt_for_paths` -> background `upload_file`), `send_composer_message` (background `create_post` -> merge into `chat_caches` & `active_thread`, rebuild timeline, scroll to bottom), and `search_gifs`.
- Render `render_composer` in `src/chat.rs` for `render_chat_session` (`main_pane`) and `render_thread_panel`, plus `Important`/`Urgent` priority badges in `render_post_row_element`.

### Task 5: Verification
- Run `cargo fmt --check`, `cargo check`, and `cargo test`.
