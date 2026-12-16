// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Source abstraction layer for 4DA
//!
//! This module defines the trait that all information sources must implement.
//! Sources include: Hacker News, arXiv, RSS feeds, GitHub, Reddit, etc.
//!
//! The abstraction enables:
//! - Easy addition of new sources
//! - Consistent interface for fetching and processing
//! - Unified caching strategy
//! - Parallel fetching across sources

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tracing::info;

pub mod access;
pub mod arxiv;
pub mod bluesky;
pub mod crates_io;
pub mod cve;
pub(crate) mod cve_matching;
pub mod devto;
pub mod fallback;
pub(crate) mod feed_admission;
pub mod freshness;
pub mod github;
pub mod go_modules;
pub mod hackernews;
pub mod huggingface;
pub mod lemmy;
pub mod lobsters;
pub mod mastodon;
pub(crate) mod npm_negative_cache;
pub mod npm_registry;
pub mod osv;
pub(crate) mod osv_collapse;
mod osv_live;
mod osv_types;
pub mod papers_with_code;
pub mod producthunt;
pub mod pypi;
pub mod rate_limiter;
pub mod reddit;
pub mod rss;
pub(crate) mod source_class;
pub mod stack_signals;
pub mod stackoverflow;
pub mod twitter;
pub mod youtube;

/// Get the shared HTTP client (clone is free - Arc-based).
/// Delegates to `crate::http_client::HTTP_CLIENT` — single connection pool for the whole app.
pub fn shared_client() -> reqwest::Client {
    crate::http_client::HTTP_CLIENT.clone()
}

/// Extract text content from an XML tag, handling attributes and CDATA sections.
///
/// Shared across all XML-parsing source adapters (RSS, YouTube, arXiv,
/// Product Hunt, fallback). Handles tags with attributes (e.g. `<title type="html">`)
/// and unwraps `<![CDATA[...]]>` sections.
pub(crate) fn extract_tag(xml: &str, tag: &str) -> Option<String> {
    let open_tag = format!("<{tag}");
    let close_tag = format!("</{tag}>");

    let start_pos = xml.find(&open_tag)?;
    let content_start = xml[start_pos..].find('>')? + start_pos + 1;
    let end_pos = xml[content_start..].find(&close_tag)? + content_start;

    let content = xml[content_start..end_pos].trim();

    if content.starts_with("<![CDATA[") && content.ends_with("]]>") {
        Some(content[9..content.len() - 3].to_string())
    } else {
        Some(content.to_string())
    }
}

/// Check HTTP response status and return a `SourceError::Network` on failure.
/// Replaces the duplicated `if !status.is_success()` pattern across adapters.
///
/// Prefer [`classify_http_response`] — it triages 429/503/403 into the
/// retry-aware variants first and falls through to this for everything else.
pub(crate) fn check_http_status(
    status: reqwest::StatusCode,
    source_name: &str,
) -> SourceResult<()> {
    if !status.is_success() {
        tracing::warn!(status = %status, source = source_name, "HTTP request failed");
        return Err(SourceError::Network(format!(
            "{source_name} error: HTTP {}",
            status.as_u16()
        )));
    }
    Ok(())
}

/// Upper bound on any honoured `Retry-After`, in seconds (6 hours).
///
/// A server can announce an arbitrarily distant cooldown (arXiv has been seen
/// to return a date days out during an outage). We record the hint but never
/// let it park a source beyond one escalation cycle — the circuit breaker's own
/// ceiling is the same 6 hours, so the two agree.
pub(crate) const MAX_RETRY_AFTER_SECS: u64 = 6 * 60 * 60;

/// Parse an HTTP `Retry-After` value into seconds from now.
///
/// RFC 9110 §10.2.3 allows two forms and both appear in the wild:
/// - delta-seconds: `Retry-After: 120`
/// - an HTTP-date:  `Retry-After: Wed, 21 Oct 2015 07:28:00 GMT`
///
/// A date already in the past yields `Some(0)` (retry immediately), NOT `None`
/// — the server did announce a cooldown, it has simply already elapsed.
/// Unparseable input yields `None`. The result is capped at
/// [`MAX_RETRY_AFTER_SECS`].
pub(crate) fn parse_retry_after(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Form 1: delta-seconds.
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs.min(MAX_RETRY_AFTER_SECS));
    }

    // Form 2: HTTP-date. chrono's RFC-2822 parser covers IMF-fixdate
    // ("Wed, 21 Oct 2015 07:28:00 GMT"); the explicit format string is the
    // fallback for servers that omit the zone entirely.
    let target = chrono::DateTime::parse_from_rfc2822(trimmed)
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(trimmed, "%a, %d %b %Y %H:%M:%S GMT")
                .map(|naive| naive.and_utc())
        })
        .ok()?;

    let delta = target
        .signed_duration_since(chrono::Utc::now())
        .num_seconds();
    // A past date is a real (already-elapsed) announcement, not a parse failure.
    Some(u64::try_from(delta).unwrap_or(0).min(MAX_RETRY_AFTER_SECS))
}

/// Read the `Retry-After` header out of a response's headers, if present and parseable.
pub(crate) fn retry_after_from_headers(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_retry_after)
}

/// Triage an HTTP response into the shared [`SourceError`] taxonomy.
///
/// This is THE status gate for source adapters — every adapter previously
/// re-implemented the same 429/403 preamble before delegating the generic tail
/// to [`check_http_status`]. It takes the whole response, not just the status,
/// because the status alone throws away the one thing a rate-limiting server
/// tells us that we cannot guess: how long to stay away.
///
/// See [`classify_http_status_with_retry_after`] for the mapping.
pub(crate) fn classify_http_response(
    response: &reqwest::Response,
    source_name: &str,
) -> SourceResult<()> {
    classify_http_status_with_retry_after(
        response.status(),
        retry_after_from_headers(response.headers()),
        source_name,
    )
}

/// Shared body of [`classify_http_response`]. The mapping:
///
/// - `429 Too Many Requests` → [`SourceError::RateLimited`] (retryable, backs off)
/// - `503 Service Unavailable` WITH a `Retry-After` → [`SourceError::RateLimited`]
/// - `403 Forbidden` → [`SourceError::Forbidden`] (NOT retryable — needs a credential)
/// - any other non-2xx → [`SourceError::Network`] via [`check_http_status`]
/// - 2xx → `Ok(())`
///
/// `source_name` names the endpoint in the error message (e.g. `"Dev.to API"`).
///
/// Status codes an adapter treats specially (404 → `Ok(None)`, 410 → skip, 401 →
/// auth prompt) must be checked BEFORE calling this, since the generic tail
/// would otherwise claim them as a network error.
///
/// The 503 split is deliberate: a bare 503 is an outage — a network error, and
/// the escalating breaker is the right response. A 503 that names a cooldown is
/// a server explicitly asking us to wait, which is what arXiv returns under
/// load, and honouring it is cheaper than being banned.
pub(crate) fn classify_http_status_with_retry_after(
    status: reqwest::StatusCode,
    retry_after_secs: Option<u64>,
    source_name: &str,
) -> SourceResult<()> {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(SourceError::rate_limited_after(
            format!("{source_name} rate limited (HTTP 429)"),
            retry_after_secs,
        ));
    }
    if status == reqwest::StatusCode::SERVICE_UNAVAILABLE && retry_after_secs.is_some() {
        return Err(SourceError::rate_limited_after(
            format!("{source_name} unavailable (HTTP 503, Retry-After honoured)"),
            retry_after_secs,
        ));
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        return Err(SourceError::Forbidden(format!(
            "{source_name} forbidden (HTTP 403)"
        )));
    }
    check_http_status(status, source_name)
}

// ============================================================================
// Scalability limits — guards for 100+ source configurations
// ============================================================================

/// Maximum number of sources a user can configure.
/// Calibrated for 500 concurrent sources with 15-connection parallel fetch:
/// 500 sources ÷ 15 concurrent × 2.5s rate limit = ~83s per cycle.
/// DB handles ~100,000 items comfortably in SQLite with WAL mode.
pub const MAX_SOURCES: usize = 500;

// ============================================================================
// Source Item - Universal representation of content from any source
// ============================================================================

/// A single item from any source (HN story, arXiv paper, RSS entry, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceItem {
    /// Unique identifier within the source (e.g., HN id, arXiv id)
    pub source_id: String,

    /// The source type this came from
    pub source_type: String,

    /// Item title
    pub title: String,

    /// Optional URL to the content
    pub url: Option<String>,

    /// Scraped/extracted content (may be empty if scraping failed)
    pub content: String,

    /// Optional metadata (authors, tags, score, etc.)
    pub metadata: Option<serde_json::Value>,
}

impl SourceItem {
    /// Create a new source item
    pub fn new(source_type: &str, source_id: &str, title: &str) -> Self {
        Self {
            source_id: source_id.to_string(),
            source_type: source_type.to_string(),
            title: title.to_string(),
            url: None,
            content: String::new(),
            metadata: None,
        }
    }

    /// Set the URL
    pub fn with_url(mut self, url: Option<String>) -> Self {
        self.url = url;
        self
    }

    /// Set the content
    pub fn with_content(mut self, content: String) -> Self {
        self.content = content;
        self
    }

    /// Set metadata
    pub fn with_metadata(mut self, metadata: serde_json::Value) -> Self {
        self.metadata = Some(metadata);
        self
    }

    /// Build text for embedding (title + content)
    pub fn embedding_text(&self) -> String {
        if self.content.is_empty() {
            self.title.clone()
        } else {
            format!("{}\n\n{}", self.title, self.content)
        }
    }

    /// Extract structured tags from source metadata.
    ///
    /// Different sources store tags under different keys:
    /// - SO/Dev.to/Lobsters/HF: `metadata.tags`
    /// - GitHub: `metadata.topics`
    /// - crates.io: `metadata.keywords` + `metadata.categories`
    /// - arXiv: `metadata.categories` (mapped from taxonomy codes)
    pub fn extract_structured_tags(&self) -> Vec<String> {
        let meta = match &self.metadata {
            Some(m) => m,
            None => return Vec::new(),
        };

        let mut tags = Vec::new();

        // Primary: "tags" (SO, Dev.to, Lobsters, HuggingFace)
        if let Some(arr) = meta.get("tags").and_then(|v| v.as_array()) {
            for val in arr {
                if let Some(s) = val.as_str() {
                    tags.push(s.to_lowercase());
                }
            }
        }

        // GitHub: "topics"
        if let Some(arr) = meta.get("topics").and_then(|v| v.as_array()) {
            for val in arr {
                if let Some(s) = val.as_str() {
                    tags.push(s.to_lowercase());
                }
            }
        }

        // crates.io: "keywords"
        if let Some(arr) = meta.get("keywords").and_then(|v| v.as_array()) {
            for val in arr {
                if let Some(s) = val.as_str() {
                    tags.push(s.to_lowercase());
                }
            }
        }

        // arXiv/crates.io: "categories" — map taxonomy codes to topic vocabulary
        if let Some(cats) = meta.get("categories") {
            let cat_strs: Vec<String> = if let Some(arr) = cats.as_array() {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            } else if let Some(s) = cats.as_str() {
                s.split_whitespace().map(String::from).collect()
            } else {
                Vec::new()
            };

            for cat in cat_strs {
                let lower = cat.to_lowercase();
                // arXiv taxonomy mapping
                let mapped = match lower.as_str() {
                    "cs.ai" => Some("ai"),
                    "cs.lg" | "cs.ml" | "stat.ml" => Some("machine learning"),
                    "cs.cl" | "cs.lt" => Some("nlp"),
                    "cs.cv" => Some("computer vision"),
                    "cs.cr" => Some("security"),
                    "cs.db" => Some("database"),
                    "cs.dc" | "cs.ds" => Some("distributed"),
                    "cs.pl" => Some("programming languages"),
                    "cs.se" => Some("software engineering"),
                    "cs.ne" => Some("neural networks"),
                    "cs.ir" => Some("information retrieval"),
                    "cs.os" => Some("operating systems"),
                    "cs.ni" | "cs.networking" => Some("networking"),
                    "cs.ro" => Some("robotics"),
                    _ => None,
                };

                if let Some(topic) = mapped {
                    tags.push(topic.to_string());
                } else {
                    // crates.io categories are already descriptive (e.g., "encoding", "no-std")
                    tags.push(lower);
                }
            }
        }

        tags.dedup();
        tags
    }
}

// ============================================================================
// Source Trait - Interface all sources must implement
// ============================================================================

/// Configuration for a source
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceConfig {
    /// Whether this source is enabled
    pub enabled: bool,

    /// Maximum items to fetch per update
    pub max_items: usize,

    /// The polling interval this source declares, reported with the source
    /// list. No fetch path reads it: what a cycle enforces is
    /// [`Source::min_refetch_secs`].
    pub fetch_interval_secs: u64,

    /// Source-specific configuration (JSON)
    pub custom: Option<serde_json::Value>,
}

impl Default for SourceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 30,
            fetch_interval_secs: 300, // 5 minutes
            custom: None,
        }
    }
}

/// Result type for source operations
pub type SourceResult<T> = Result<T, SourceError>;

/// Errors that can occur during source operations
#[derive(Debug, Clone)]
pub enum SourceError {
    /// Network error fetching data
    Network(String),
    /// Error parsing response
    Parse(String),
    /// Rate limited by source (HTTP 429, or 503 with a `Retry-After`).
    ///
    /// `retry_after_secs` is the server's OWN announced cooldown when it sent
    /// one. It is the single most useful number a rate-limiting source gives
    /// us: the retry layer sleeps for it instead of guessing, and the circuit
    /// breaker stores it as a floor under the reopen cooldown. `None` means the
    /// server said nothing — fall back to the fixed backoff.
    RateLimited {
        message: String,
        retry_after_secs: Option<u64>,
    },
    /// Forbidden / auth error (HTTP 403) — not retryable
    Forbidden(String),
    /// Source is disabled
    Disabled,
    /// Other error
    Other(String),
}

impl SourceError {
    /// A rate-limit error with no server-announced cooldown.
    pub(crate) fn rate_limited(message: impl Into<String>) -> Self {
        SourceError::RateLimited {
            message: message.into(),
            retry_after_secs: None,
        }
    }

    /// A rate-limit error carrying the server's announced cooldown, if any.
    pub(crate) fn rate_limited_after(
        message: impl Into<String>,
        retry_after_secs: Option<u64>,
    ) -> Self {
        SourceError::RateLimited {
            message: message.into(),
            retry_after_secs: retry_after_secs.map(|s| s.min(MAX_RETRY_AFTER_SECS)),
        }
    }

    /// The server-announced cooldown in seconds, if this error carries one.
    pub(crate) fn retry_after_secs(&self) -> Option<u64> {
        match self {
            SourceError::RateLimited {
                retry_after_secs, ..
            } => *retry_after_secs,
            _ => None,
        }
    }
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceError::Network(msg) => write!(f, "Network error: {msg}"),
            SourceError::Parse(msg) => write!(f, "Parse error: {msg}"),
            SourceError::RateLimited {
                message,
                retry_after_secs: Some(secs),
            } => write!(f, "Rate limited: {message} (retry after {secs}s)"),
            SourceError::RateLimited { message, .. } => write!(f, "Rate limited: {message}"),
            SourceError::Forbidden(msg) => write!(f, "Forbidden: {msg}"),
            SourceError::Disabled => write!(f, "Source disabled"),
            SourceError::Other(msg) => write!(f, "Error: {msg}"),
        }
    }
}

impl std::error::Error for SourceError {}

// ============================================================================
// Source Manifest - Declarative metadata for scaling to 100+ sources
// ============================================================================

/// Category for grouping sources in the UI and filtering
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceCategory {
    Security,
    PackageRegistry,
    News,
    Social,
    Research,
    Community,
    General,
}

/// Declarative metadata for a source — category, default content type,
/// display hints, and quality gate configuration. Sources declare this
/// once; the system uses it for classification, UI grouping, quality
/// filtering, and registration without hardcoding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceManifest {
    pub category: SourceCategory,
    /// Content type slug (e.g., "security_advisory", "release_notes", "discussion")
    pub default_content_type: &'static str,
    /// Scoring multiplier for this content type (e.g., 1.30 for security)
    pub default_multiplier: f32,
    /// Short display label (e.g., "HN", "CVE", "npm")
    pub label: &'static str,
    /// Color hint for UI badges (e.g., "orange", "red", "blue")
    pub color_hint: &'static str,
    /// Minimum title word count to pass quality gate (filters IDs/hashes)
    pub min_title_words: u8,
    /// Whether items must be in the user's language to pass
    pub require_user_language: bool,
    /// Whether items need developer-relevance keywords to pass
    pub require_dev_relevance: bool,
    /// News-feed freshness bound: an item whose PUBLICATION date is more than
    /// this many days old is dropped at ingest, and a held row that was
    /// already this old when first ingested loses its feed verdict
    /// (`stale_news`). `None` = no age bound (registries, advisories,
    /// research — an old release or paper can still be news to the user).
    /// Items without a parseable publication date always pass: the gate
    /// drops only what is PROVABLY old. Values live in one table,
    /// [`freshness::news_max_item_age_days`], so the ingest gate and the
    /// verdict boundary (which has no `Source` in hand) cannot drift.
    pub max_item_age_days: Option<u32>,
}

impl Default for SourceManifest {
    fn default() -> Self {
        Self {
            category: SourceCategory::General,
            default_content_type: "discussion",
            default_multiplier: 1.0,
            label: "",
            color_hint: "gray",
            min_title_words: 3,
            require_user_language: false,
            require_dev_relevance: false,
            max_item_age_days: None,
        }
    }
}

/// Drop items whose publication date is older than the manifest's
/// `max_item_age_days` (news freshness gate, 2026-10-02 adversarial audit).
///
/// Measured live that day: 40 of the 193 dated items in the Signal feed were
/// more than 90 days old and 29 more than a year — Lobste.rs archive pages
/// poisoning the plain feed URL, and RSS feeds delivering their back
/// catalogue on first ingest ("Why async Rust?", 2023; "Announcing axum
/// 0.8.0", 2025-01). Nothing at ingest ever looked at an item's age:
/// `freshness::validate_freshness` only reports the NEWEST item, on the
/// legacy path, and never drops.
///
/// This is an ingest rule, not a score change: scoring's staleness discount
/// deliberately discounts rather than kills, and still applies to whatever
/// passes here. Undated items pass. Logs a per-source drop count.
pub fn drop_items_past_max_age(
    items: Vec<SourceItem>,
    manifest: &SourceManifest,
) -> Vec<SourceItem> {
    let Some(max_days) = manifest.max_item_age_days else {
        return items;
    };
    let now = chrono::Utc::now();
    let before = items.len();
    let mut source_type = None;
    let kept: Vec<SourceItem> = items
        .into_iter()
        .filter(|item| {
            let stale = freshness::exceeds_max_age(item, max_days, now);
            if stale && source_type.is_none() {
                source_type = Some(item.source_type.clone());
            }
            !stale
        })
        .collect();
    let dropped = before - kept.len();
    if dropped > 0 {
        info!(
            target: "4da::freshness",
            source = source_type.as_deref().unwrap_or(manifest.label),
            dropped,
            kept = kept.len(),
            max_age_days = max_days,
            "News freshness gate: dropped items published before the source's max age"
        );
    }
    kept
}

// ============================================================================
// Source Quality Gate — algorithmic pre-scoring filter
// ============================================================================

/// Algorithmic quality gate that runs AFTER fetch but BEFORE items enter
/// the scoring pipeline. Uses the source's manifest to determine thresholds.
/// Returns only items that pass all quality checks.
pub fn apply_source_quality_gate(
    items: Vec<SourceItem>,
    manifest: &SourceManifest,
) -> Vec<SourceItem> {
    let user_lang = crate::i18n::get_user_language();

    // Gate 0: news freshness (see `drop_items_past_max_age`).
    drop_items_past_max_age(items, manifest)
        .into_iter()
        .filter(|item| {
            // Gate 1: Minimum title word count (filters raw IDs, hashes, codes)
            let word_count = item
                .title
                .split_whitespace()
                .filter(|w| w.len() >= 2)
                .count();
            if word_count < manifest.min_title_words as usize {
                return false;
            }

            // Gate 2: Language filter (if source produces mixed-language content)
            if manifest.require_user_language {
                let detected = crate::language_detect::detect_language_with_content(
                    &item.title,
                    &item.content,
                );
                if detected != user_lang && detected != "en" {
                    return false;
                }
            }

            // Gate 3: Developer relevance (for general-audience sources like social feeds)
            if manifest.require_dev_relevance {
                let text = format!(
                    "{} {}",
                    item.title,
                    &item.content[..item.content.floor_char_boundary(200)]
                )
                .to_lowercase();
                let dev_terms = [
                    "code",
                    "dev",
                    "api",
                    "bug",
                    "rust",
                    "python",
                    "javascript",
                    "typescript",
                    "react",
                    "node",
                    "docker",
                    "kubernetes",
                    "git",
                    "deploy",
                    "database",
                    "server",
                    "frontend",
                    "backend",
                    "cli",
                    "open source",
                    "release",
                    "update",
                    "security",
                    "vulnerability",
                    "package",
                    "library",
                    "framework",
                    "algorithm",
                    "machine learning",
                    "ai",
                    "llm",
                    "model",
                    "gpu",
                    "compiler",
                    "linux",
                    "programming",
                    "software",
                    "engineer",
                    "startup",
                    "saas",
                    "tech",
                ];
                if !dev_terms.iter().any(|t| text.contains(t)) {
                    return false;
                }
            }

            true
        })
        .collect()
}

/// Seconds between two fetches of a source that sets no floor of its own
/// ([`Source::min_refetch_secs`]): the five minutes every source had.
pub const DEFAULT_MIN_REFETCH_SECS: u64 = 300;

/// The trait that all information sources must implement
#[async_trait]
pub trait Source: Send + Sync {
    /// Unique identifier for this source type (e.g., "hackernews", "arxiv")
    fn source_type(&self) -> &'static str;

    /// Human-readable name for this source
    fn name(&self) -> &'static str;

    /// Get the current configuration
    fn config(&self) -> &SourceConfig;

    /// Update the configuration
    fn set_config(&mut self, config: SourceConfig);

    /// Shortest time, in seconds, between two fetches of this source. A
    /// background refresh skips the source while its last successful fetch
    /// (`sources.last_fetch`, so the app and the scheduled engine share it) is
    /// younger than this. A source whose endpoint is metered overrides it.
    fn min_refetch_secs(&self) -> u64 {
        DEFAULT_MIN_REFETCH_SECS
    }

    /// Fetch new items from this source
    ///
    /// Returns a list of items without content populated.
    /// Content scraping happens separately for better parallelization.
    async fn fetch_items(&self) -> SourceResult<Vec<SourceItem>>;

    /// Deep fetch for comprehensive initial scans
    ///
    /// Sources can override this to fetch from multiple endpoints/categories.
    /// Default implementation just calls fetch_items().
    async fn fetch_items_deep(&self, _items_per_category: usize) -> SourceResult<Vec<SourceItem>> {
        // Default: just use regular fetch
        self.fetch_items().await
    }

    /// Scrape/extract content for a single item.
    /// Default returns the item's existing content (sufficient when the feed/API
    /// already provides full text). Override for sources that need a second fetch.
    async fn scrape_content(&self, item: &SourceItem) -> SourceResult<String> {
        Ok(item.content.clone())
    }

    /// Declarative metadata — category, default content type, display hints.
    /// Override this to declare your source's identity. Default: General/Discussion.
    fn manifest(&self) -> SourceManifest {
        SourceManifest::default()
    }

    /// Per-feed errors from the last `fetch_items()` call.
    /// Multi-feed sources (RSS, YouTube, Twitter) override this to report
    /// which individual feeds failed, even when the adapter succeeds overall.
    /// Returns `Vec<(feed_origin, error_message)>`.
    fn feed_errors(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

// ============================================================================
// Source Registry - Manages all available sources
// ============================================================================

/// Registry of all available sources
pub struct SourceRegistry {
    sources: Vec<Box<dyn Source>>,
}

impl SourceRegistry {
    /// Create a new empty registry
    pub fn new() -> Self {
        Self {
            sources: Vec::new(),
        }
    }

    /// Register a source
    pub fn register(&mut self, source: Box<dyn Source>) {
        info!(
            name = source.name(),
            source_type = source.source_type(),
            "Registered source"
        );
        self.sources.push(source);
    }

    /// Get all registered sources
    pub fn sources(&self) -> &[Box<dyn Source>] {
        &self.sources
    }

    /// Get enabled sources only
    pub fn enabled_sources(&self) -> Vec<&dyn Source> {
        self.sources
            .iter()
            .filter(|s| s.config().enabled)
            .map(std::convert::AsRef::as_ref)
            .collect()
    }

    /// Get a source by type
    pub fn get_source(&self, source_type: &str) -> Option<&dyn Source> {
        self.sources
            .iter()
            .find(|s| s.source_type() == source_type)
            .map(std::convert::AsRef::as_ref)
    }

    /// Get source count
    pub fn count(&self) -> usize {
        self.sources.len()
    }
}

impl Default for SourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// Canonical Source Factory — THE ONLY place sources are instantiated
// ============================================================================

/// Build all source adapters. This is the single source of truth for
/// source instantiation. Adding a new source: create the file, add one
/// line here. Everything else (registry, DB, frontend) follows automatically.
pub fn build_all_sources() -> Vec<Box<dyn Source>> {
    use crate::source_fetching::{
        load_github_languages_from_settings, load_rss_feeds_from_settings, load_twitter_settings,
        load_youtube_channels_from_settings,
    };

    let rss_feeds = load_rss_feeds_from_settings();
    let (twitter_handles, x_api_key) = load_twitter_settings();
    let youtube_channels = load_youtube_channels_from_settings();
    let github_languages = load_github_languages_from_settings();

    // Shape the high-frequency content sources to the user's ACE-detected stack instead of
    // the founder-skewed hard-coded defaults. `detect()` returns empty signals when nothing
    // is detected (fresh install / skipped scan), and each `with_*` constructor falls back to
    // its own default on an empty list — so the no-signal path is unchanged.
    let stack = stack_signals::detect();

    vec![
        // News
        Box::new(hackernews::HackerNewsSource::new()),
        Box::new(github::GitHubSource::with_languages(github_languages)),
        Box::new(rss::RssSource::with_feeds(rss_feeds)),
        Box::new(youtube::YouTubeSource::with_channels(youtube_channels)),
        Box::new(producthunt::ProductHuntSource::new()),
        // Research
        Box::new(arxiv::ArxivSource::new()),
        Box::new(huggingface::HuggingFaceSource::new()),
        Box::new(papers_with_code::PapersWithCodeSource::new()),
        // Community
        Box::new(reddit::RedditSource::with_subreddits(
            stack.reddit_subreddits(),
        )),
        Box::new(lemmy::LemmySource::new()),
        Box::new(mastodon::MastodonSource::new()),
        Box::new(lobsters::LobstersSource::new()),
        Box::new(devto::DevtoSource::new()),
        Box::new(stackoverflow::StackOverflowSource::with_tags(
            stack.stackoverflow_tags(),
        )),
        // Social
        Box::new(twitter::TwitterSource::with_handles(twitter_handles).with_api_key(x_api_key)),
        // Bluesky is NOT stack-shaped: its search API requires auth, so the adapter
        // reads the public "What's Hot" feed, which takes no query. See `bluesky.rs`.
        Box::new(bluesky::BlueskySource::new()),
        // Security
        Box::new(cve::CveSource::new()),
        Box::new(osv::OsvSource::new()),
        // Package Registries (ACE-integrated)
        Box::new(npm_registry::NpmRegistrySource::new()),
        Box::new(pypi::PypiSource::new()),
        Box::new(crates_io::CratesIoSource::new()),
        Box::new(go_modules::GoModulesSource::new()),
    ]
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod adapter_resilience_tests;

#[cfg(test)]
mod http_status_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_source_item_embedding_text() {
        let item = SourceItem::new("test", "123", "Test Title");
        assert_eq!(item.embedding_text(), "Test Title");

        let item_with_content = item.with_content("Some content here".to_string());
        assert_eq!(
            item_with_content.embedding_text(),
            "Test Title\n\nSome content here"
        );
    }

    fn dated(source: &str, id: &str, days_ago: i64) -> SourceItem {
        let at = chrono::Utc::now() - chrono::Duration::days(days_ago);
        SourceItem::new(source, id, "A perfectly ordinary dev title")
            .with_metadata(serde_json::json!({ "published_at": at.to_rfc3339() }))
    }

    fn ids(items: &[SourceItem]) -> Vec<&str> {
        items.iter().map(|i| i.source_id.as_str()).collect()
    }

    #[test]
    fn quality_gate_drops_news_older_than_the_manifest_bound() {
        let manifest = SourceManifest {
            max_item_age_days: Some(30),
            ..SourceManifest::default()
        };
        let items = vec![
            dated("rss", "fresh", 1),
            dated("rss", "edge", 29),
            dated("rss", "archive", 31),
            dated("rss", "ancient", 900),
            SourceItem::new("rss", "undated", "A perfectly ordinary dev title"),
        ];
        let kept = apply_source_quality_gate(items, &manifest);
        assert_eq!(ids(&kept), vec!["fresh", "edge", "undated"]);
    }

    #[test]
    fn unbounded_manifest_keeps_old_items() {
        // Registries / advisories declare no bound: a 2-year-old release passes.
        let items = vec![dated("crates_io", "old-release", 700)];
        let kept = drop_items_past_max_age(items, &SourceManifest::default());
        assert_eq!(ids(&kept), vec!["old-release"]);
    }

    #[test]
    fn every_manifest_reads_the_one_age_table() {
        // The persist boundary reads `news_max_item_age_days` by source type;
        // the ingest gate reads the manifest. They must never disagree.
        for source in build_all_sources() {
            let st = source.source_type();
            assert_eq!(
                source.manifest().max_item_age_days,
                freshness::news_max_item_age_days(st),
                "manifest of `{st}` drifted from the age table"
            );
            if matches!(
                source.manifest().category,
                SourceCategory::PackageRegistry | SourceCategory::Security
            ) {
                assert_eq!(source.manifest().max_item_age_days, None, "{st}");
            }
        }
    }

    #[test]
    fn test_source_config_default() {
        let config = SourceConfig::default();
        assert!(config.enabled);
        assert_eq!(config.max_items, 30);
        assert_eq!(config.fetch_interval_secs, 300);
    }
}
