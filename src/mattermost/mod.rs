mod channels;
mod client;
mod error;
mod files;
mod me;
mod models;
mod posts;
mod sidebar;
mod teams;
mod transport;
mod users;

pub use channels::ChannelPostsQuery;
pub use client::{MattermostClient, ServerSession};
#[allow(unused_imports)]
pub use error::{MattermostError, TlsFailureKind, TransportError};
pub use models::*;
pub use sidebar::{
    SidebarSectionOptions, UNREADS_CATEGORY_TYPE, apply_posted_to_sidebar,
    build_sidebar_sections_with_display, build_sidebar_sections_with_settings, calculate_unread,
    mark_channels_read_optimistically, resolve_group_unread_channels,
};
#[allow(unused_imports)]
pub use transport::{
    DEFAULT_BINARY_MAX_BYTES, DEFAULT_JSON_MAX_BYTES, HttpMethod, HttpRequest, HttpResponse,
    HttpTransport, UreqTransport,
};

#[cfg(test)]
pub(crate) use transport::test_support::InMemoryTransport;

#[cfg(test)]
mod tests;
