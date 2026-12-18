use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

use regex::{Regex, RegexBuilder};

use crate::mattermost::MattermostUser;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeywordPattern {
    pub pattern: String,
    pub case_sensitive: bool,
}

impl KeywordPattern {
    pub fn new(pattern: impl Into<String>, case_sensitive: bool) -> Self {
        Self {
            pattern: pattern.into(),
            case_sensitive,
        }
    }
}

/// Builds Mention Keywords from `user` and `user.notify_props`.
///
/// Mirrors Mattermost's `getCurrentUserMentionKeys`:
/// - `mention_keys` (comma-separated, case-insensitive)
/// - `user.first_name` (case-sensitive) when `notify_props["first_name"] == "true"`
/// - `@channel`, `@all`, `@here` (case-insensitive) when `notify_props["channel"] == "true"`
/// - `@{user.username}` (case-insensitive) always when `user.username` is non-empty
pub fn build_mention_keys(user: &MattermostUser) -> Vec<KeywordPattern> {
    build_mention_keys_for_channel(user, false)
}

/// Builds Mention Keywords, optionally excluding channel-wide mentions
/// (`@channel`, `@all`, `@here`) when `ignore_channel_mentions` is `true`.
pub fn build_mention_keys_for_channel(
    user: &MattermostUser,
    ignore_channel_mentions: bool,
) -> Vec<KeywordPattern> {
    let mut keys = Vec::new();

    if let Some(raw) = user.notify_props.get("mention_keys") {
        for part in raw.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                push_unique(&mut keys, KeywordPattern::new(trimmed, false));
            }
        }
    }

    let first_name_enabled = user
        .notify_props
        .get("first_name")
        .is_some_and(|v| v == "true");
    if first_name_enabled && !user.first_name.trim().is_empty() {
        push_unique(&mut keys, KeywordPattern::new(user.first_name.trim(), true));
    }

    let channel_enabled = user
        .notify_props
        .get("channel")
        .is_some_and(|v| v == "true");
    if channel_enabled && !ignore_channel_mentions {
        for kw in ["@channel", "@all", "@here"] {
            push_unique(&mut keys, KeywordPattern::new(kw, false));
        }
    }

    if !user.username.trim().is_empty() {
        let at_username = format!("@{}", user.username.trim());
        push_unique(&mut keys, KeywordPattern::new(at_username, false));
    }

    keys
}

/// Builds Highlight Keywords from `user.notify_props["highlight_keys"]` (case-insensitive).
pub fn build_highlight_keys(user: &MattermostUser) -> Vec<KeywordPattern> {
    let mut keys = Vec::new();
    if let Some(raw) = user.notify_props.get("highlight_keys") {
        for part in raw.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                push_unique(&mut keys, KeywordPattern::new(trimmed, false));
            }
        }
    }
    keys
}

/// Builds all keywords that should be visually highlighted in chat messages:
/// Mention Keywords followed by Highlight Keywords (deduplicated).
pub fn build_all_highlightable_keys(user: &MattermostUser) -> Vec<KeywordPattern> {
    let mut keys = build_mention_keys(user);
    for hk in build_highlight_keys(user) {
        push_unique(&mut keys, hk);
    }
    keys
}

fn push_unique(keys: &mut Vec<KeywordPattern>, candidate: KeywordPattern) {
    let exists = keys.iter().any(|existing| {
        if existing.case_sensitive || candidate.case_sensitive {
            existing.case_sensitive == candidate.case_sensitive
                && existing.pattern == candidate.pattern
        } else {
            existing.pattern.eq_ignore_ascii_case(&candidate.pattern)
        }
    });
    if !exists {
        keys.push(candidate);
    }
}

/// Returns `true` if `ch` is in Mattermost's `cjkrPattern` (CJK or Cyrillic/Russian).
fn is_cjkr_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3000}'..='\u{303F}'
            | '\u{3040}'..='\u{309F}'
            | '\u{30A0}'..='\u{30FF}'
            | '\u{FF00}'..='\u{FF9F}'
            | '\u{4E00}'..='\u{9FAF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{0400}'..='\u{04FF}'
    )
}

enum CompiledMatcher {
    /// Substring match (for CJK/Russian); group 0 is the exact match.
    Substring(Regex),
    /// Word-boundary match `(^|\W)(key)(\b|_+\b)`; group 2 is the exact match.
    Boundary(Regex),
}

struct CompiledKeyword {
    matcher: CompiledMatcher,
    /// When `Some((bytes, case_sensitive))`, the pattern is pure ASCII.
    /// On pure-ASCII segments, if `bytes` is absent, no regex match is possible.
    ascii_needle: Option<(Vec<u8>, bool)>,
}

const MAX_COMPILED_KEYWORD_CACHE: usize = 256;

static COMPILED_KEYWORD_CACHE: OnceLock<
    Mutex<HashMap<KeywordPattern, Option<Arc<CompiledKeyword>>>>,
> = OnceLock::new();

fn cached_compiled_keyword(key: &KeywordPattern) -> Option<Arc<CompiledKeyword>> {
    let cache = COMPILED_KEYWORD_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(key)
    {
        return cached.clone();
    }
    let compiled = compile_keyword(key).map(Arc::new);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_COMPILED_KEYWORD_CACHE {
            guard.clear();
        }
        guard.insert(key.clone(), compiled.clone());
    }
    compiled
}

fn compile_keyword(key: &KeywordPattern) -> Option<CompiledKeyword> {
    let trimmed = key.pattern.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ascii_needle = trimmed
        .is_ascii()
        .then(|| (trimmed.as_bytes().to_vec(), key.case_sensitive));
    let escaped = regex::escape(trimmed);
    let matcher = if trimmed.chars().any(is_cjkr_char) {
        let re = RegexBuilder::new(&escaped)
            .case_insensitive(!key.case_sensitive)
            .build()
            .ok()?;
        CompiledMatcher::Substring(re)
    } else {
        let pattern = format!(r"(^|\W)({escaped})(\b|_+\b)");
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(!key.case_sensitive)
            .build()
            .ok()?;
        CompiledMatcher::Boundary(re)
    };
    Some(CompiledKeyword {
        matcher,
        ascii_needle,
    })
}

fn segment_may_match(segment: &str, compiled: &CompiledKeyword) -> bool {
    let Some((needle, case_sensitive)) = &compiled.ascii_needle else {
        return true;
    };
    if !segment.is_ascii() {
        return true;
    }
    if *case_sensitive {
        if let Ok(needle_str) = std::str::from_utf8(needle) {
            return segment.contains(needle_str);
        }
        return true;
    }
    let hay = segment.as_bytes();
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    let first_lo = needle[0].to_ascii_lowercase();
    let first_hi = needle[0].to_ascii_uppercase();
    hay.windows(needle.len())
        .any(|w| (w[0] == first_lo || w[0] == first_hi) && w.eq_ignore_ascii_case(needle))
}

fn find_matches_in_segment(
    segment: &str,
    base_offset: usize,
    compiled: &CompiledKeyword,
    out: &mut Vec<Range<usize>>,
) {
    if !segment_may_match(segment, compiled) {
        return;
    }
    match &compiled.matcher {
        CompiledMatcher::Substring(re) => {
            for m in re.find_iter(segment) {
                out.push((base_offset + m.start())..(base_offset + m.end()));
            }
        }
        CompiledMatcher::Boundary(re) => {
            let mut pos = 0;
            while pos <= segment.len() {
                let Some(caps) = re.captures(&segment[pos..]) else {
                    break;
                };
                let Some(m) = caps.get(2) else {
                    break;
                };
                let start = base_offset + pos + m.start();
                let end = base_offset + pos + m.end();
                out.push(start..end);
                // Advance to end of capture group 2 so any trailing `\W` remains
                // available for the next `(^|\W)` match (e.g. `@alice,@alice`).
                let next = pos + m.end();
                if next == pos {
                    break;
                }
                pos = next;
            }
        }
    }
}

fn parse_fence_opener(line: &str) -> Option<(char, usize)> {
    let mut spaces = 0;
    for b in line.bytes() {
        if b == b' ' {
            spaces += 1;
            if spaces > 3 {
                return None;
            }
        } else {
            break;
        }
    }
    let rest = &line[spaces..];
    let first = rest.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = rest.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let info = &rest[count..];
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, count))
}

fn is_fence_closer(line: &str, fence_char: char, min_len: usize) -> bool {
    let mut spaces = 0;
    for b in line.bytes() {
        if b == b' ' {
            spaces += 1;
            if spaces > 3 {
                return false;
            }
        } else {
            break;
        }
    }
    let rest = &line[spaces..];
    let count = rest.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && rest[count..].trim().is_empty()
}

/// Splits `text` into contiguous `(range, is_code)` segments covering all bytes,
/// marking fenced code blocks (```` ``` ```` / `~~~`) and inline backtick code spans
/// as `is_code = true`.
fn split_prose_and_code_ranges(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut segments = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    let mut prose_start: Option<usize> = None;
    let mut offset = 0;

    for line in text.split_inclusive('\n') {
        let line_start = offset;
        let line_end = offset + line.len();
        offset = line_end;

        let line_no_nl = line.strip_suffix('\n').unwrap_or(line);
        let line_no_cr = line_no_nl.strip_suffix('\r').unwrap_or(line_no_nl);

        if let Some((fence_char, min_len)) = active_fence {
            segments.push((line_start..line_end, true));
            if is_fence_closer(line_no_cr, fence_char, min_len) {
                active_fence = None;
            }
        } else if let Some(fence) = parse_fence_opener(line_no_cr) {
            if let Some(ps) = prose_start.take() {
                split_inline_code_spans(text, ps..line_start, &mut segments);
            }
            segments.push((line_start..line_end, true));
            active_fence = Some(fence);
        } else if prose_start.is_none() {
            prose_start = Some(line_start);
        }
    }

    if let Some(ps) = prose_start {
        split_inline_code_spans(text, ps..text.len(), &mut segments);
    }

    segments
}

fn split_inline_code_spans(
    full_text: &str,
    range: Range<usize>,
    out: &mut Vec<(Range<usize>, bool)>,
) {
    let slice = &full_text[range.clone()];
    let bytes = slice.as_bytes();
    let mut i = 0;
    let mut prose_start = 0;

    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let tick_start = i;
        while i < bytes.len() && bytes[i] == b'`' {
            i += 1;
        }
        let tick_len = i - tick_start;

        let mut search = i;
        let mut close_end = None;
        while search < bytes.len() {
            if bytes[search] == b'`' {
                let run_start = search;
                while search < bytes.len() && bytes[search] == b'`' {
                    search += 1;
                }
                if search - run_start == tick_len {
                    close_end = Some(search);
                    break;
                }
            } else {
                search += 1;
            }
        }

        if let Some(end) = close_end {
            if tick_start > prose_start {
                out.push((
                    (range.start + prose_start)..(range.start + tick_start),
                    false,
                ));
            }
            out.push(((range.start + tick_start)..(range.start + end), true));
            prose_start = end;
            i = end;
        }
    }

    if prose_start < bytes.len() {
        out.push(((range.start + prose_start)..range.end, false));
    }
}

/// Returns sorted, non-overlapping UTF-8 byte ranges in `text` matching any of `keys`,
/// skipping fenced code blocks and inline code spans.
pub fn find_highlight_ranges(text: &str, keys: &[KeywordPattern]) -> Vec<Range<usize>> {
    if text.is_empty() || keys.is_empty() {
        return Vec::new();
    }
    let compiled: Vec<Arc<CompiledKeyword>> =
        keys.iter().filter_map(cached_compiled_keyword).collect();
    if compiled.is_empty() {
        return Vec::new();
    }

    let mut raw_ranges = Vec::new();
    for (seg_range, is_code) in split_prose_and_code_ranges(text) {
        if is_code {
            continue;
        }
        let segment = &text[seg_range.clone()];
        for ck in &compiled {
            find_matches_in_segment(segment, seg_range.start, ck, &mut raw_ranges);
        }
    }

    if raw_ranges.is_empty() {
        return raw_ranges;
    }

    raw_ranges.sort_by_key(|r| (r.start, Reverse(r.end)));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(raw_ranges.len());
    for r in raw_ranges {
        if let Some(last) = merged.last_mut()
            && r.start < last.end
        {
            if r.end > last.end {
                last.end = r.end;
            }
            continue;
        }
        merged.push(r);
    }
    merged
}

/// Returns `true` if `text` matches `key` outside of fenced code blocks and inline code spans.
#[cfg_attr(not(test), allow(dead_code))]
pub fn matches_keyword(text: &str, key: &KeywordPattern) -> bool {
    let Some(compiled) = cached_compiled_keyword(key) else {
        return false;
    };
    let mut ranges = Vec::new();
    for (seg_range, is_code) in split_prose_and_code_ranges(text) {
        if is_code {
            continue;
        }
        find_matches_in_segment(
            &text[seg_range.clone()],
            seg_range.start,
            &compiled,
            &mut ranges,
        );
        if !ranges.is_empty() {
            return true;
        }
    }
    false
}

/// Returns `true` if `text` matches any keyword in `keys` outside of code blocks/spans.
pub fn matches_any_keyword(text: &str, keys: &[KeywordPattern]) -> bool {
    !find_highlight_ranges(text, keys).is_empty()
}

/// Reusable helper for runtime notification checks (Ticket #25):
/// returns `true` if `text` contains any of `user`'s Mention Keywords,
/// respecting `ignore_channel_mentions`.
pub fn matches_user_mentions(
    text: &str,
    user: &MattermostUser,
    ignore_channel_mentions: bool,
) -> bool {
    let keys = build_mention_keys_for_channel(user, ignore_channel_mentions);
    matches_any_keyword(text, &keys)
}

/// Wraps matched non-code prose tokens in inline `<mark>...</mark>` tags for Markdown rendering.
/// Fenced code blocks and inline code spans are left untouched.
pub fn highlight_markdown_prose<'a>(text: &'a str, keys: &[KeywordPattern]) -> Cow<'a, str> {
    let ranges = find_highlight_ranges(text, keys);
    if ranges.is_empty() {
        return Cow::Borrowed(text);
    }

    let mut out = String::with_capacity(text.len() + ranges.len() * 13);
    let mut cursor = 0;
    for range in ranges {
        out.push_str(&text[cursor..range.start]);
        out.push_str("<mark>");
        out.push_str(&text[range.clone()]);
        out.push_str("</mark>");
        cursor = range.end;
    }
    out.push_str(&text[cursor..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sample_user() -> MattermostUser {
        let mut notify_props = HashMap::new();
        notify_props.insert("first_name".to_string(), "true".to_string());
        notify_props.insert("channel".to_string(), "true".to_string());
        notify_props.insert(
            "mention_keys".to_string(),
            "alice, urgent , , @alice".to_string(),
        );
        notify_props.insert("highlight_keys".to_string(), "deploy, incident".to_string());
        MattermostUser {
            id: "u1".to_string(),
            username: "alice".to_string(),
            first_name: "Alice".to_string(),
            notify_props,
            ..Default::default()
        }
    }

    #[test]
    fn build_mention_and_highlight_keys_respects_notify_props_and_channel_ignore() {
        let user = sample_user();
        let mention_keys = build_mention_keys(&user);
        assert_eq!(
            mention_keys,
            vec![
                KeywordPattern::new("alice", false),
                KeywordPattern::new("urgent", false),
                KeywordPattern::new("@alice", false),
                KeywordPattern::new("Alice", true),
                KeywordPattern::new("@channel", false),
                KeywordPattern::new("@all", false),
                KeywordPattern::new("@here", false),
            ]
        );

        let without_channel = build_mention_keys_for_channel(&user, true);
        assert!(!without_channel.iter().any(|k| k.pattern == "@channel"));
        assert!(!without_channel.iter().any(|k| k.pattern == "@all"));
        assert!(!without_channel.iter().any(|k| k.pattern == "@here"));
        assert!(without_channel.iter().any(|k| k.pattern == "@alice"));

        let highlight_keys = build_highlight_keys(&user);
        assert_eq!(
            highlight_keys,
            vec![
                KeywordPattern::new("deploy", false),
                KeywordPattern::new("incident", false),
            ]
        );

        let all_keys = build_all_highlightable_keys(&user);
        assert_eq!(all_keys.len(), 9);
    }

    #[test]
    fn matcher_handles_case_sensitivity_word_boundaries_and_cjkr_substrings() {
        let first_name_key = KeywordPattern::new("Alice", true);
        assert!(matches_keyword("Hello Alice!", &first_name_key));
        assert!(!matches_keyword("Hello alice!", &first_name_key));

        let mention_key = KeywordPattern::new("urgent", false);
        assert!(matches_keyword("URGENT: check this", &mention_key));
        assert!(matches_keyword("very urgent_!", &mention_key));
        assert!(!matches_keyword("insurgent", &mention_key));
        assert!(!matches_keyword("urgent123", &mention_key));

        let at_user = KeywordPattern::new("@alice", false);
        assert!(matches_keyword("ping @Alice,@alice", &at_user));
        assert!(!matches_keyword("email foo@alice.com", &at_user));

        // CJK & Russian substring matching
        let ru_key = KeywordPattern::new("привет", false);
        assert!(matches_keyword("Всем Приветы!", &ru_key));

        let jp_key = KeywordPattern::new("語テ", false);
        assert!(matches_keyword("日本語テスト", &jp_key));

        // Helper for Ticket #25
        let user = sample_user();
        assert!(matches_user_mentions("Hey @channel!", &user, false));
        assert!(!matches_user_mentions("Hey @channel!", &user, true));
        assert!(matches_user_mentions("Hey @alice!", &user, true));
    }

    #[test]
    fn highlighting_skips_fenced_code_blocks_and_inline_code_spans() {
        let keys = vec![
            KeywordPattern::new("@alice", false),
            KeywordPattern::new("deploy", false),
        ];

        let input = "Hey @alice, check `deploy` and ``@alice``.\n```rust\nlet deploy = \"@alice\";\n```\nReady to deploy now!";
        let highlighted = highlight_markdown_prose(input, &keys);
        assert_eq!(
            highlighted.as_ref(),
            "Hey <mark>@alice</mark>, check `deploy` and ``@alice``.\n```rust\nlet deploy = \"@alice\";\n```\nReady to <mark>deploy</mark> now!"
        );

        let ranges = find_highlight_ranges(input, &keys);
        assert_eq!(ranges.len(), 2);
        assert_eq!(&input[ranges[0].clone()], "@alice");
        assert_eq!(&input[ranges[1].clone()], "deploy");

        // Tilde fence also skipped
        let tilde = "~~~\ndeploy @alice\n~~~\ndeploy";
        assert_eq!(
            highlight_markdown_prose(tilde, &keys).as_ref(),
            "~~~\ndeploy @alice\n~~~\n<mark>deploy</mark>"
        );
    }

    #[test]
    fn compiled_keyword_cache_reuses_arc_across_repeated_lookups() {
        let key = KeywordPattern::new("unique_cache_probe_kw_9f3a", false);
        let first = cached_compiled_keyword(&key).expect("compiled keyword");
        let second = cached_compiled_keyword(&key).expect("cached keyword");
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn ascii_prefilter_preserves_unicode_case_and_boundary_matching() {
        let ci_ascii = KeywordPattern::new("Deploy", false);
        let cs_ascii = KeywordPattern::new("Alice", true);
        let ru_key = KeywordPattern::new("привет", false);

        // Case-insensitive ASCII
        assert!(matches_keyword("ready to DEPLOY now", &ci_ascii));
        // Case-sensitive ASCII
        assert!(matches_keyword("Hello Alice!", &cs_ascii));
        assert!(!matches_keyword("Hello alice!", &cs_ascii));
        // Non-ASCII prose containing ASCII keyword (falls back to regex)
        assert!(matches_keyword("Привет deploy мир", &ci_ascii));
        // Unicode CJK/Cyrillic keyword
        assert!(matches_keyword("Всем Приветы!", &ru_key));
        // Adjacent punctuation / repeated boundary matches
        let at_alice = vec![KeywordPattern::new("@alice", false)];
        let ranges = find_highlight_ranges("@alice,@ALICE", &at_alice);
        assert_eq!(ranges.len(), 2);
    }
}
