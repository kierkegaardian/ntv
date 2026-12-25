use clap::Args;
use serde::Serialize;

#[derive(Debug, Args, Serialize)]
pub struct HistoryOptions {
    /// Also list records that are not saves, and every file of each save.
    #[arg(long)]
    #[serde(skip)]
    pub details: bool,
    /// Case-insensitive substring (case-sensitive in JSON) of the visible saved intent.
    #[arg(long)]
    text: Option<String>,
    /// Literal file or subtree whose changes to include.
    #[arg(long)]
    path: Option<String>,
    /// Inclusive YYYY-MM-DD in UTC.
    #[arg(long)]
    since: Option<String>,
    #[arg(long)]
    until: Option<String>,
    /// Maximum results, from 1 through 1000.
    #[arg(long, default_value_t = 50)]
    limit: usize,
    #[arg(long, default_value_t = 0)]
    offset: usize,
}

impl HistoryOptions {
    /// The options an MCP `history` call gives (same defaults as the flags).
    pub fn new(
        text: Option<String>,
        path: Option<String>,
        since: Option<String>,
        until: Option<String>,
        limit: usize,
        offset: usize,
    ) -> Self {
        Self {
            details: false,
            text,
            path,
            since,
            until,
            limit,
            offset,
        }
    }
    /// The `--path` filter as typed.
    pub fn path(&self) -> Option<String> {
        self.path.clone()
    }
    pub fn query(&self) -> ntv_core::HistoryQuery {
        ntv_core::HistoryQuery {
            text: self.text.clone(),
            path: self.path.clone(),
            since: self.since.clone(),
            until: self.until.clone(),
            limit: Some(self.limit),
            offset: self.offset,
        }
    }
}
