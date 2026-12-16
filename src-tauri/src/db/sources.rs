// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Source item CRUD, feedback, source registry, and health tracking.

use rusqlite::{params, OptionalExtension, Result as SqliteResult};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use tracing::info;

use crate::sources::source_class::enabled_source_sql;

use super::item_embeddings::{attach_embeddings, stored_item_columns, stored_item_from_row};
use super::StoredSourceItem;
use super::{embedding_to_blob, hash_content_parts, Database, ScoringStatsAggregate};

/// Maximum history depth for free-tier users (30 days in hours).
/// Signal and trial users have unlimited history access.
pub const FREE_HISTORY_LIMIT_HOURS: i64 = 30 * 24;

// Cache for feedback topic summary — invalidated on feedback writes.
static FEEDBACK_TOPIC_CACHE: LazyLock<Mutex<Option<Vec<FeedbackTopicSummary>>>> =
    LazyLock::new(|| Mutex::new(None));

/// Invalidate the feedback topic summary cache.
/// Must be called after any feedback write (record_feedback, etc.).
pub(crate) fn invalidate_feedback_topic_cache() {
    let mut cache = FEEDBACK_TOPIC_CACHE.lock().unwrap_or_else(|e| {
        tracing::warn!("FEEDBACK_TOPIC_CACHE mutex poisoned, recovering");
        e.into_inner()
    });
    *cache = None;
}

// ============================================================================
// Circuit breaker cooldown ladder
// ============================================================================

/// Cooldown tiers, in seconds, indexed by how many times a circuit has
/// half-opened WITHOUT an intervening success: 10 minutes, 1 hour, 6 hours.
///
/// A fixed cooldown is the wrong shape for a source that is deliberately
/// refusing us. Retrying arXiv every 10 minutes forever is not resilience —
/// it is the behaviour the rate limit exists to stop, and it kept the source
/// pinned in `circuit_open` (observed live 2026-09-07). Each release that does
/// not earn a success buys the source more room.
const CIRCUIT_COOLDOWN_TIERS_SECS: [i64; 3] = [10 * 60, 60 * 60, 6 * 60 * 60];

/// Highest tier index that is ever stored, so the column stays bounded.
/// `CIRCUIT_COOLDOWN_TIERS_SECS` saturates at its last entry anyway.
const MAX_CIRCUIT_REOPEN_TIER: i64 = 2;

/// Seconds a circuit stays open before it half-opens.
///
/// The tier ladder sets the base; a server-announced `Retry-After` raises it
/// but never lowers it. Honouring the announcement is the whole point — a
/// source that told us "come back in an hour" and got a knock at 10 minutes
/// learns nothing except that we do not listen.
///
/// Shared by BOTH breakers ([`Database::is_circuit_open`] for a source and
/// [`Database::is_feed_circuit_open`] for one feed within a source) so the two
/// cannot drift apart — they previously disagreed, 10 minutes against a hard
/// 30, with nothing explaining why.
pub(crate) fn circuit_cooldown_secs(reopen_count: i64, retry_after_secs: Option<i64>) -> i64 {
    let tier = reopen_count.clamp(0, MAX_CIRCUIT_REOPEN_TIER) as usize;
    let base = CIRCUIT_COOLDOWN_TIERS_SECS[tier];
    let announced = retry_after_secs.unwrap_or(0).max(0);
    base.max(announced)
}

/// Source types the user has turned off (`sources.enabled = 0`), on an
/// already-locked connection — for paths that filter rows in Rust rather
/// than with [`crate::sources::source_class::enabled_source_sql`].
pub(crate) fn disabled_source_types_on(
    conn: &rusqlite::Connection,
) -> SqliteResult<std::collections::HashSet<String>> {
    let mut stmt = conn.prepare_cached("SELECT source_type FROM sources WHERE enabled = 0")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    rows.collect()
}

// ============================================================================
// Types
// ============================================================================

/// Source info tuple: (source_type, name, enabled, last_fetch)
pub type SourceInfo = (String, String, bool, Option<String>);

#[derive(Debug, Clone, serde::Serialize)]
pub struct SourceHealthRecord {
    pub source_type: String,
    pub status: String,
    pub last_success: Option<String>,
    pub last_error: Option<String>,
    pub error_count: i64,
    pub consecutive_failures: i64,
    pub items_fetched: i64,
    pub response_time_ms: i64,
    pub checked_at: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FeedHealth {
    pub feed_origin: String,
    pub source_type: String,
    pub consecutive_failures: i64,
    pub total_successes: i64,
    pub total_failures: i64,
    pub last_success_at: Option<String>,
    pub last_failure_at: Option<String>,
    pub last_error: Option<String>,
    pub circuit_open: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FeedbackTopicSummary {
    pub topic: String,
    pub saves: i64,
    pub dismissals: i64,
    pub net_score: f64,
}

// ============================================================================
// Source Item Operations
// ============================================================================

impl Database {
    /// Per-source relevance YIELD over a recent window, for adaptive fetch
    /// throttling. Returns `source_type -> (scored_count, hit_rate)` where
    /// `hit_rate` is the fraction of recently-scored items from that source that
    /// scored at or above `floor`. Only scored items (pipeline >= 1) count; the
    /// window keeps the metric adaptive to interest shifts. See
    /// `source_fetching::yield_throttle`.
    pub fn get_source_relevance_yields(
        &self,
        window_days: i64,
        floor: f64,
    ) -> SqliteResult<HashMap<String, (i64, f64)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT source_type,
                    COUNT(*) AS scored,
                    AVG(CASE WHEN relevance_score >= ?1 THEN 1.0 ELSE 0.0 END) AS hit_rate
             FROM source_items
             WHERE relevance_score IS NOT NULL
               AND scored_pipeline_version >= 1
               AND created_at > datetime('now', ?2)
             GROUP BY source_type",
        )?;
        let rows = stmt.query_map(params![floor, format!("-{} days", window_days)], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, i64>(1)?, row.get::<_, f64>(2)?),
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (source_type, stats) = row?;
            map.insert(source_type, stats);
        }
        Ok(map)
    }

    /// Store or update a source item (also updates vec0 index).
    /// Language is auto-detected from title text via `whichlang`.
    ///
    /// The FTS5 index is NOT touched here: `trg_source_items_fts_*` (schema 104) mirror
    /// every insert/update/delete on `source_items` into `source_items_fts`. Writing it
    /// by hand is what diverged the index in the first place — see
    /// [`Database::install_fts_sync_triggers_and_rebuild`].
    pub fn upsert_source_item(
        &self,
        source_type: &str,
        source_id: &str,
        url: Option<&str>,
        title: &str,
        content: &str,
        embedding: &[f32],
    ) -> SqliteResult<i64> {
        let conn = self.conn.lock();
        let content_hash = hash_content_parts(&[title, content]);
        let embedding_blob = embedding_to_blob(embedding);
        let detected_lang = crate::language_detect::detect_language_with_content(title, content);

        let existing_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM source_items WHERE source_type = ?1 AND source_id = ?2",
                params![source_type, source_id],
                |row| row.get(0),
            )
            .ok();

        // The vector is stored once, in `source_vec` (Phase 126,
        // `db::item_embeddings`); `source_items.embedding` stays empty.
        let tx = conn.unchecked_transaction()?;
        if let Some(id) = existing_id {
            tx.execute(
                "UPDATE source_items SET url = ?1, title = ?2, content = ?3, content_hash = ?4, detected_lang = ?5, last_seen = datetime('now') WHERE id = ?6",
                params![url, title, content, content_hash, detected_lang, id],
            )?;
            super::item_embeddings::write_item_vector(&tx, id, &embedding_blob)?;
            tx.commit()?;
            Ok(id)
        } else {
            tx.execute(
                "INSERT INTO source_items (source_type, source_id, url, title, content, content_hash, embedding, detected_lang, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, X'', ?7, datetime('now'))",
                params![source_type, source_id, url, title, content, content_hash, detected_lang],
            )?;
            // Safe under the FTS insert trigger: SQLite restores last_insert_rowid()
            // to the outer statement's value once a trigger program ends.
            let id = tx.last_insert_rowid();
            super::item_embeddings::write_item_vector(&tx, id, &embedding_blob)?;
            tx.commit()?;
            Ok(id)
        }
    }

    /// Batch upsert source items in a transaction (much faster than individual calls).
    /// Tuple: (source_type, source_id, url, title, content, embedding, detected_lang, content_type, cve_ids, feed_origin, tags).
    ///
    /// FTS5 upkeep is the `trg_source_items_fts_*` triggers' job (schema 104), not this
    /// function's — see [`Database::install_fts_sync_triggers_and_rebuild`].
    #[allow(clippy::type_complexity)]
    pub fn batch_upsert_source_items(
        &self,
        items: &[(
            String,
            String,
            Option<String>,
            String,
            String,
            Vec<f32>,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )],
    ) -> SqliteResult<usize> {
        let conn = self.conn.lock();
        let mut count = 0;
        let tx = conn.unchecked_transaction()?;
        {
            let mut check_stmt = tx.prepare_cached(
                "SELECT id FROM source_items WHERE source_type = ?1 AND source_id = ?2",
            )?;
            // The UPDATE arm re-ingests an item the fetch pipeline chose to
            // replace, so it stamps `content_updated_at` — the differential
            // selection re-scores on it. Value-aware, keyed on `content_hash`:
            // a re-ingest that produces byte-identical content is NOT a
            // change, and stamping it anyway would degrade "changed" back into
            // "seen" (the touch semantics the change-based differential
            // exists to replace). SQLite evaluates every RHS against the OLD
            // row, so the CASE compares the stored hash even though the same
            // statement assigns the new one.
            let mut update_stmt = tx.prepare_cached(
                "UPDATE source_items SET url = ?1, title = ?2, content = ?3, \
                 content_updated_at = CASE WHEN COALESCE(content_hash, '') <> ?4 \
                                           THEN datetime('now') \
                                           ELSE content_updated_at END, \
                 content_hash = ?4, \
                 detected_lang = ?5, \
                 content_type = COALESCE(?6, source_items.content_type), \
                 cve_ids = COALESCE(?7, source_items.cve_ids), \
                 feed_origin = COALESCE(?8, source_items.feed_origin), \
                 tags = COALESCE(?9, source_items.tags), \
                 published_at = COALESCE(source_items.published_at, ?10), \
                 last_seen = datetime('now') WHERE id = ?11",
            )?;
            // The vector goes to `source_vec` only (Phase 126).
            let mut insert_stmt = tx.prepare_cached(
                "INSERT INTO source_items (source_type, source_id, url, title, content, content_hash, \
                 embedding, detected_lang, content_type, cve_ids, feed_origin, tags, published_at, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, X'', ?7, ?8, ?9, ?10, ?11, ?12, datetime('now'))",
            )?;

            for (
                source_type,
                source_id,
                url,
                title,
                content,
                embedding,
                detected_lang,
                content_type,
                cve_ids,
                feed_origin,
                tags,
                published_at,
            ) in items
            {
                let content_hash = hash_content_parts(&[title, content]);
                let embedding_blob = embedding_to_blob(embedding);

                let existing_id: Option<i64> = check_stmt
                    .query_row(params![source_type, source_id], |row| row.get(0))
                    .ok();

                if let Some(id) = existing_id {
                    update_stmt.execute(params![
                        url.as_deref(),
                        title,
                        content,
                        content_hash,
                        detected_lang,
                        content_type,
                        cve_ids,
                        feed_origin,
                        tags,
                        published_at,
                        id
                    ])?;
                    super::item_embeddings::write_item_vector(&tx, id, &embedding_blob)?;
                } else {
                    insert_stmt.execute(params![
                        source_type,
                        source_id,
                        url.as_deref(),
                        title,
                        content,
                        content_hash,
                        detected_lang,
                        content_type,
                        cve_ids,
                        feed_origin,
                        tags,
                        published_at
                    ])?;
                    let id = tx.last_insert_rowid();
                    super::item_embeddings::write_item_vector(&tx, id, &embedding_blob)?;
                }
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// Batch upsert source items that failed embedding (stored as pending for retry).
    ///
    /// This function used to write `source_items` and never touch `source_items_fts`,
    /// so anything that failed embedding was unsearchable and left the external-content
    /// index inconsistent with its content table. The `trg_source_items_fts_*` triggers
    /// (schema 104) now index these rows on the way in, with no statement here to forget.
    #[allow(clippy::type_complexity)]
    pub fn batch_upsert_pending_source_items(
        &self,
        items: &[(String, String, Option<String>, String, String, String)],
    ) -> SqliteResult<usize> {
        let conn = self.conn.lock();
        let mut count = 0;
        let tx = conn.unchecked_transaction()?;
        {
            let mut check_stmt = tx.prepare_cached(
                "SELECT id FROM source_items WHERE source_type = ?1 AND source_id = ?2",
            )?;
            let mut update_stmt = tx.prepare_cached(
                "UPDATE source_items SET url = ?1, title = ?2, content = ?3, content_hash = ?4, embed_text = ?5, embedding_status = 'pending', last_seen = datetime('now') WHERE id = ?6",
            )?;
            let mut insert_stmt = tx.prepare_cached(
                "INSERT INTO source_items (source_type, source_id, url, title, content, content_hash, embedding, embedding_status, embed_text, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, X'', 'pending', ?7, datetime('now'))",
            )?;

            for (source_type, source_id, url, title, content, embed_text) in items {
                let content_hash = hash_content_parts(&[title, content]);

                let existing_id: Option<i64> = check_stmt
                    .query_row(params![source_type, source_id], |row| row.get(0))
                    .ok();

                if let Some(id) = existing_id {
                    update_stmt.execute(params![
                        url.as_deref(),
                        title,
                        content,
                        content_hash,
                        embed_text,
                        id
                    ])?;
                } else {
                    insert_stmt.execute(params![
                        source_type,
                        source_id,
                        url.as_deref(),
                        title,
                        content,
                        content_hash,
                        embed_text
                    ])?;
                }
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// Get items with pending embeddings for retry. A source the user turned
    /// off is not embedded (AD-054).
    pub fn get_pending_embedding_items(
        &self,
        limit: usize,
    ) -> SqliteResult<Vec<(i64, String, String, String)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT id, source_type, source_id, COALESCE(embed_text, title || ' ' || content)
             FROM source_items
             WHERE embedding_status = 'pending' AND {enabled}
             ORDER BY created_at DESC
             LIMIT ?1",
            enabled = crate::sources::source_class::enabled_source_sql("source_type"),
        ))?;

        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;

        rows.collect()
    }

    /// Upgrade a pending item to complete after successful re-embedding.
    ///
    /// Stamps `content_updated_at`: the embedding (and often the enriched
    /// content it was computed from) just arrived, so the item's scoring
    /// inputs changed and the differential selection must re-score it.
    pub fn upgrade_pending_to_complete(&self, id: i64, embedding: &[f32]) -> SqliteResult<()> {
        let conn = self.conn.lock();
        let embedding_blob = embedding_to_blob(embedding);

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE source_items SET embedding_status = 'complete', embed_text = NULL, \
             content_updated_at = datetime('now') WHERE id = ?1",
            params![id],
        )?;
        // `source_vec` is a sqlite-vec `vec0` VIRTUAL table, which does NOT honour
        // `OR REPLACE` conflict resolution — it raises "UNIQUE constraint failed on
        // source_vec primary key" instead (an `INSERT OR REPLACE` here once
        // failed silently on every re-embed, stranding 887 items `pending`).
        // `write_item_vector` does UPDATE-then-INSERT and invalidates the
        // item's context match when the vector changed.
        super::item_embeddings::write_item_vector(&tx, id, &embedding_blob)?;
        tx.commit()?;

        Ok(())
    }

    /// Count source items with a usable embedding — the pool the candidate
    /// selector draws from. Used for pre-score coverage instrumentation: the
    /// gap between this and the per-pass candidate count is what gets dropped
    /// BEFORE scoring, so selection (not the scorer) is the true recall lever.
    pub fn count_embedded_source_items(&self) -> SqliteResult<i64> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT COUNT(*) FROM source_items WHERE embedding_status = 'complete'",
            [],
            |row| row.get(0),
        )
    }

    /// Update an item with enriched content fetched from its URL.
    ///
    /// Sets `embedding_status = 'pending'` so the embedding pipeline picks it up
    /// for re-embedding with the richer content on the next cycle, and stamps
    /// `content_updated_at` — enrichment replaced the content, so the
    /// differential selection must re-score the item.
    pub fn update_enriched_content(
        &self,
        id: i64,
        content: &str,
        content_hash: &str,
        embed_text: &str,
    ) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE source_items
             SET content = ?1, content_hash = ?2, embed_text = ?3, embedding_status = 'pending',
                 content_updated_at = datetime('now')
             WHERE id = ?4",
            params![content, content_hash, embed_text, id],
        )?;
        Ok(())
    }

    /// Check if a source item exists (for incremental updates)
    pub fn source_item_exists(&self, source_type: &str, source_id: &str) -> SqliteResult<bool> {
        let conn = self.conn.lock();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM source_items WHERE source_type = ?1 AND source_id = ?2",
            params![source_type, source_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Get a single source item by type and id (for cache lookup)
    pub fn get_source_item(
        &self,
        source_type: &str,
        source_id: &str,
    ) -> SqliteResult<Option<StoredSourceItem>> {
        let conn = self.conn.lock();
        let item = conn
            .query_row(
                &format!(
                    "SELECT {} FROM source_items
                     WHERE source_type = ?1 AND source_id = ?2
                     AND (embedding_status IS NULL OR embedding_status = 'complete')",
                    stored_item_columns("")
                ),
                params![source_type, source_id],
                stored_item_from_row,
            )
            .optional()?;
        let Some(item) = item else {
            return Ok(None);
        };
        let mut items = [item];
        attach_embeddings(&conn, &mut items)?;
        let [item] = items;
        Ok(Some(item))
    }

    /// The `source_items.id` for each `(source_type, source_id)` key, in input
    /// order; `None` where no row exists. Any embedding status — a pending row
    /// is still the item's durable identity.
    pub fn source_item_row_ids(&self, keys: &[(&str, &str)]) -> SqliteResult<Vec<Option<i64>>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM source_items WHERE source_type = ?1 AND source_id = ?2",
        )?;
        keys.iter()
            .map(|(source_type, source_id)| {
                stmt.query_row(params![source_type, source_id], |row| row.get(0))
                    .optional()
            })
            .collect()
    }

    /// Load embeddings for a set of item IDs. Used by topic clustering to
    /// compute cosine similarity without loading full item content.
    /// Returns (id, embedding) pairs.
    pub fn get_embeddings_for_ids(&self, ids: &[i64]) -> SqliteResult<Vec<(i64, Vec<f32>)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let conn = self.conn.lock();
        let mut vectors = super::item_embeddings::load_item_vectors(&conn, ids)?;
        // Input order; an id with no vector (pending, or gone) is omitted.
        Ok(ids
            .iter()
            .filter_map(|id| vectors.remove(id).map(|v| (*id, v)))
            .collect())
    }

    /// Update last_seen timestamp for an existing item.
    ///
    /// Deliberately does NOT stamp `content_updated_at`: a touch means "the
    /// source window still contains this item", not "this item changed".
    /// Selecting the differential on touches was exactly the 2026-08-25
    /// finding — every fetch cycle touches all re-seen cached items, so the
    /// selection re-picked the whole cap every cycle.
    pub fn touch_source_item(&self, source_type: &str, source_id: &str) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE source_items SET last_seen = datetime('now') WHERE source_type = ?1 AND source_id = ?2",
            params![source_type, source_id],
        )?;
        Ok(())
    }

    /// Refresh the tags column (topics + engagement keys) for an item the
    /// fetch path re-saw. Engagement counts (favourites/score/likes) grow
    /// after first ingest, and a re-see while the item is still inside the
    /// source window is the ONLY moment they can refresh — without this, a
    /// post fetched minutes after publication carries `0` engagement forever
    /// and the community-signal escape hatch never opens for it.
    ///
    /// Stamps `content_updated_at` — but ONLY when the tags VALUE actually
    /// differs. Refreshed engagement must trigger re-scoring (the UGC
    /// community-signal escape hatch depends on the differential re-selecting
    /// an item after its counts grow), yet the fetch path calls this on EVERY
    /// re-seen item, most of which come back byte-identical.
    ///
    /// Stamping unconditionally made "changed" mean "seen", which is exactly
    /// the touch semantics the change-based differential replaced: measured
    /// live 2026-08-25, one cycle after the differential shipped, 700 items
    /// had `content_updated_at` move while only 172 had genuinely arrived —
    /// so the differential still selected its 500-item cap every cycle.
    /// Value-aware stamping is done in ONE statement (no read-modify-write
    /// race): the CASE compares the stored tags to the incoming ones and
    /// leaves the timestamp untouched when they match.
    pub fn update_source_item_tags(
        &self,
        source_type: &str,
        source_id: &str,
        tags: &str,
    ) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE source_items \
             SET content_updated_at = CASE WHEN COALESCE(tags, '') <> ?3 \
                                           THEN datetime('now') \
                                           ELSE content_updated_at END, \
                 tags = ?3 \
             WHERE source_type = ?1 AND source_id = ?2",
            params![source_type, source_id, tags],
        )?;
        Ok(())
    }

    /// Get recent source_id values for a given source type (for duplicate detection).
    pub fn get_recent_source_item_ids(
        &self,
        source_type: &str,
        limit: usize,
    ) -> SqliteResult<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT source_id FROM source_items WHERE source_type = ?1 ORDER BY last_seen DESC LIMIT ?2",
        )?;
        let ids = stmt
            .query_map(params![source_type, limit as i64], |row| {
                row.get::<_, String>(0)
            })?
            .filter_map(std::result::Result::ok)
            .collect();
        Ok(ids)
    }

    /// Get source items by type
    pub fn get_source_items(
        &self,
        source_type: &str,
        limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM source_items
             WHERE source_type = ?1
             ORDER BY last_seen DESC
             LIMIT ?2",
            stored_item_columns("")
        ))?;
        let mut items = stmt
            .query_map(params![source_type, limit as i64], stored_item_from_row)?
            .collect::<SqliteResult<Vec<_>>>()?;
        attach_embeddings(&conn, &mut items)?;
        Ok(items)
    }

    /// Get recent source items respecting the free-tier history gate.
    ///
    /// Free users are limited to 30 days of history (`FREE_HISTORY_LIMIT_HOURS`).
    /// Signal / trial users receive the full requested window.
    /// The gate is applied at the SQL level so older items are never loaded.
    ///
    /// **IMPORTANT:** This now routes through `get_items_balanced_by_source`
    /// to guarantee per-source diversity. Previously, high-volume sources
    /// (Reddit/Lobsters/Devto) would flood the LIMIT budget and starve
    /// low-volume chapters (Security/Research/Dependencies). The balanced
    /// query caps each source at `limit / 10` items minimum, leaving
    /// headroom for up to 20 sources while still honoring the overall cap.
    pub fn get_items_tiered(
        &self,
        requested_hours: i64,
        limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        let effective_hours = if crate::settings::is_signal() {
            requested_hours
        } else {
            requested_hours.min(FREE_HISTORY_LIMIT_HOURS)
        };
        // Per-source cap: at minimum 50, at most limit/5 — ensures every source
        // that has items gets representation, while heavy sources can still
        // contribute more than their fair share when they dominate.
        let per_source = (limit / 5).max(50);
        self.get_items_balanced_by_source(effective_hours, per_source, limit)
    }

    /// Get recent items with **per-source-type diversity** — guarantees each
    /// active source contributes up to `per_source_cap` of its most recent
    /// items, then the global `overall_limit` trims the union.
    ///
    /// This prevents the "one noisy source drowns out the rest" problem:
    /// without this, `ORDER BY last_seen DESC LIMIT 1000` lets Reddit/Lobsters
    /// monopolize the budget and leaves Security/Research/Dependencies chapters
    /// empty. The balanced query uses a window function partitioned by
    /// `source_type` so each source gets a fair slice. A source the user
    /// turned off contributes nothing (AD-054).
    pub(crate) fn get_items_balanced_by_source(
        &self,
        hours: i64,
        per_source_cap: usize,
        overall_limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        let conn = self.read_conn();
        let cutoff = chrono::Utc::now() - chrono::Duration::hours(hours);
        let cutoff_str = cutoff.format("%Y-%m-%d %H:%M:%S").to_string();
        let mut stmt = conn.prepare(&format!(
            "WITH ranked AS (
                SELECT id,
                       ROW_NUMBER() OVER (
                         PARTITION BY source_type
                         ORDER BY COALESCE(published_at, created_at) DESC
                       ) AS rn
                FROM source_items
                WHERE COALESCE(published_at, created_at) >= ?1 AND {enabled}
             )
             SELECT {cols}
             FROM ranked r JOIN source_items si ON si.id = r.id
             WHERE r.rn <= ?2
             ORDER BY COALESCE(si.published_at, si.created_at) DESC
             LIMIT ?3",
            cols = stored_item_columns("si."),
            enabled = enabled_source_sql("source_type"),
        ))?;
        let mut items = stmt
            .query_map(
                params![cutoff_str, per_source_cap as i64, overall_limit as i64],
                stored_item_from_row,
            )?
            .collect::<SqliteResult<Vec<_>>>()?;
        attach_embeddings(&conn, &mut items)?;
        Ok(items)
    }

    /// Get recent source items within a time window (hours)
    #[cfg(test)]
    pub(crate) fn get_items_since_hours(
        &self,
        hours: i64,
        limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        let conn = self.read_conn();
        let cutoff = chrono::Utc::now() - chrono::Duration::hours(hours);
        let cutoff_str = cutoff.format("%Y-%m-%d %H:%M:%S").to_string();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM source_items
             WHERE last_seen >= ?1
             ORDER BY last_seen DESC
             LIMIT ?2",
            stored_item_columns("")
        ))?;
        let mut items = stmt
            .query_map(params![cutoff_str, limit as i64], stored_item_from_row)?
            .collect::<SqliteResult<Vec<_>>>()?;
        attach_embeddings(&conn, &mut items)?;
        Ok(items)
    }

    /// Get items added since a specific ISO timestamp (for differential analysis).
    /// Respects free-tier 30-day history gate.
    pub fn get_items_since_timestamp_tiered(
        &self,
        since: &str,
        limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        if crate::settings::is_signal() {
            self.get_items_since_timestamp(since, limit)
        } else {
            // Free tier: clamp to 30-day floor even if `since` is older
            let cutoff_30d = chrono::Utc::now() - chrono::Duration::hours(FREE_HISTORY_LIMIT_HOURS);
            let cutoff_str = cutoff_30d.format("%Y-%m-%d %H:%M:%S").to_string();
            // Use whichever is more recent: the requested timestamp or the 30-day cutoff
            let effective_since = if since > cutoff_str.as_str() {
                since.to_string()
            } else {
                cutoff_str
            };
            self.get_items_since_timestamp(&effective_since, limit)
        }
    }

    /// Items that are NEW or CHANGED since a specific timestamp — the
    /// differential-analysis selection.
    ///
    /// The predicate is `created_at > since OR content_updated_at > since`,
    /// NOT `last_seen > since`. `last_seen` was wrong because touch != change:
    /// every fetch cycle touches ALL re-seen cached items, so the old
    /// predicate re-selected the whole window up to the cap every cycle
    /// (headless receipts showed items_scored=500 constantly, 2026-08-25 live)
    /// — the write hysteresis then suppressed 93-100% of the resulting writes,
    /// so the compute was pure waste. `content_updated_at` moves only when the
    /// item actually changed (content replaced, engagement/tags refreshed,
    /// embedding upgraded, enrichment landed); a NULL simply never matches, so
    /// legacy rows are selected only when newly created. Freshness decay for
    /// unchanged items is the rolling refresh's job
    /// ([`Database::get_freshness_refresh_batch`]), not this selection's.
    /// A source the user turned off is not selected (AD-054).
    pub(crate) fn get_items_since_timestamp(
        &self,
        since: &str,
        limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM source_items
             WHERE (created_at > ?1 OR content_updated_at > ?1) AND {}
             ORDER BY COALESCE(content_updated_at, created_at) DESC
             LIMIT ?2",
            stored_item_columns(""),
            enabled_source_sql("source_type"),
        ))?;
        let mut items = stmt
            .query_map(params![since, limit as i64], stored_item_from_row)?
            .collect::<SqliteResult<Vec<_>>>()?;
        attach_embeddings(&conn, &mut items)?;
        Ok(items)
    }

    /// The stalest-scored slice of the recent window, for the rolling
    /// freshness refresh: items still inside the source window
    /// (`last_seen > now - window_hours`), **curated items first**, then the
    /// longest-unscored (`feed_relevant DESC, COALESCE(scored_at,
    /// '1970-01-01') ASC` — never-stamped legacy rows rotate through first).
    ///
    /// The feed-first ordering is measured, not cosmetic. The 7-day window
    /// holds ~25,000 items live (2026-08-25), so a 100-item budget re-walks
    /// the whole window in ~250 cycles — roughly a day and a half, NOT the
    /// few hours an earlier version of this comment claimed. Raising the
    /// budget to close that gap would spend 3x the compute on drift that the
    /// 0.05 write hysteresis mostly absorbs anyway. The ~500-item curated feed
    /// is what the user actually sees ranked, and at 100/cycle it refreshes
    /// completely every ~5 cycles (~50 minutes) — accurate decay exactly where
    /// it is visible, at the same cost. Background items still rotate, just
    /// behind the feed.
    ///
    /// Companion to the change-based differential selection
    /// ([`Database::get_items_since_timestamp`]): once the differential stops
    /// re-selecting everything the fetch path touches, an unchanged item
    /// would keep the score of its last evaluation forever — an item scored
    /// once while young would hold its fresh-boost score long after the boost
    /// decayed. Merging this batch every background cycle re-walks the whole
    /// window on a bounded budget, so freshness-tier decay keeps its cadence.
    /// Rotation is guaranteed because every scoring path stamps `scored_at`
    /// on evaluation (`persist_analysis_scores` + `mark_items_scored_version`
    /// — suppressed and zero-score evaluations included), pushing the items
    /// just evaluated to the back of this ordering.
    ///
    /// No tier clamp: callers pass a window (7 days) well inside the 30-day
    /// free-history gate. A source the user turned off is not refreshed.
    pub fn get_freshness_refresh_batch(
        &self,
        window_hours: i64,
        limit: usize,
    ) -> SqliteResult<Vec<StoredSourceItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM source_items
             WHERE last_seen > datetime('now', ?1) AND {}
             ORDER BY feed_relevant DESC, COALESCE(scored_at, '1970-01-01') ASC
             LIMIT ?2",
            stored_item_columns(""),
            enabled_source_sql("source_type"),
        ))?;
        let modifier = format!("-{window_hours} hours");
        let mut items = stmt
            .query_map(params![modifier, limit as i64], stored_item_from_row)?
            .collect::<SqliteResult<Vec<_>>>()?;
        attach_embeddings(&conn, &mut items)?;
        Ok(items)
    }

    /// Count items by source type
    pub fn source_item_count(&self, source_type: &str) -> SqliteResult<i64> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT COUNT(*) FROM source_items WHERE source_type = ?1",
            params![source_type],
            |row| row.get(0),
        )
    }

    /// Count total items
    pub fn total_item_count(&self) -> SqliteResult<i64> {
        let conn = self.read_conn();
        conn.query_row("SELECT COUNT(*) FROM source_items", [], |row| row.get(0))
    }

    // ========================================================================
    // Feedback Operations
    // ========================================================================

    /// Record user feedback
    pub fn record_feedback(&self, source_item_id: i64, relevant: bool) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO feedback (source_item_id, relevant) VALUES (?1, ?2)",
            params![source_item_id, relevant as i32],
        )?;
        drop(conn);
        invalidate_feedback_topic_cache();
        Ok(())
    }

    // ========================================================================
    // Source Registry
    // ========================================================================

    /// Register a source. The first registration seeds `enabled` from the
    /// source's class (AD-054: stack sources on, interests off); a row that
    /// already exists keeps whatever the user chose.
    pub fn register_source(&self, source_type: &str, name: &str) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO sources (source_type, name, enabled) VALUES (?1, ?2, ?3)",
            params![
                source_type,
                name,
                crate::sources::source_class::default_enabled(source_type)
            ],
        )?;
        Ok(())
    }

    /// Turn an interest on or off. Stack sources are always on (AD-054), so
    /// turning one off is refused with `Ok(false)` and nothing is written.
    /// Returns `Ok(true)` when the stored value now matches `enabled`.
    /// Creates the row when the source was never registered, so a toggle is
    /// never silently lost.
    pub fn set_source_enabled(
        &self,
        source_type: &str,
        name: &str,
        enabled: bool,
    ) -> SqliteResult<bool> {
        if !enabled && crate::sources::source_class::is_stack_source(source_type) {
            return Ok(false);
        }
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO sources (source_type, name, enabled) VALUES (?1, ?2, ?3)
             ON CONFLICT(source_type) DO UPDATE SET enabled = excluded.enabled",
            params![source_type, name, enabled],
        )?;
        Ok(true)
    }

    /// Source types the user has turned off.
    pub fn disabled_source_types(&self) -> SqliteResult<std::collections::HashSet<String>> {
        let conn = self.read_conn();
        disabled_source_types_on(&conn)
    }

    /// Update last fetch time for a source
    pub fn update_source_fetch_time(&self, source_type: &str) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE sources SET last_fetch = datetime('now') WHERE source_type = ?1",
            params![source_type],
        )?;
        Ok(())
    }

    /// Check if a specific source is enabled. A source with no row yet takes
    /// its class default (stack on, interest off — AD-054).
    pub fn is_source_enabled(&self, source_type: &str) -> bool {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT enabled FROM sources WHERE source_type = ?1",
            params![source_type],
            |row| row.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or_else(|_| crate::sources::source_class::default_enabled(source_type))
    }

    /// Get all sources with their enabled status
    pub fn get_all_sources(&self) -> SqliteResult<Vec<SourceInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT source_type, name, enabled, last_fetch FROM sources ORDER BY source_type",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)? != 0,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        rows.collect()
    }

    /// Get last fetch time for a source
    pub fn get_source_last_fetch(&self, source_type: &str) -> SqliteResult<Option<String>> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT last_fetch FROM sources WHERE source_type = ?1",
            params![source_type],
            |row| row.get(0),
        )
        .optional()
        .map(std::option::Option::flatten)
    }

    // ========================================================================
    // Source Health
    // ========================================================================

    // (circuit-breaker cooldown ladder lives in `circuit_cooldown_secs`, below
    //  the impl block — both the source and the per-feed breaker call it.)

    /// Record source health after a fetch.
    ///
    /// `retry_after_secs` is the server's announced cooldown when the failure
    /// was a rate limit that carried a `Retry-After`. It is stored as a FLOOR
    /// under the circuit-breaker cooldown — see [`Self::is_circuit_open`].
    /// A success clears both it and the reopen escalation.
    pub fn record_source_health(
        &self,
        source_type: &str,
        success: bool,
        items_fetched: i64,
        response_time_ms: i64,
        error_msg: Option<&str>,
        retry_after_secs: Option<u64>,
    ) -> SqliteResult<()> {
        let conn = self.conn.lock();

        if success {
            // last_error resets to NULL: a healthy check that still shows the
            // previous failure text is a contradiction (live rows were observed
            // 2026-08-31 with status='healthy' + a stale error at the same
            // checked_at). error_count stays — it is cumulative history.
            //
            // circuit_reopen_count resets too: the escalation ladder measures
            // reopens WITHOUT an intervening success, so one success returns
            // the source to the 10-minute tier.
            conn.execute(
                "INSERT INTO source_health (source_type, status, last_success, items_fetched, response_time_ms, consecutive_failures, checked_at)
                 VALUES (?1, 'healthy', datetime('now'), ?2, ?3, 0, datetime('now'))
                 ON CONFLICT(source_type) DO UPDATE SET
                   status = 'healthy', last_success = datetime('now'),
                   items_fetched = ?2, response_time_ms = ?3,
                   consecutive_failures = 0, last_error = NULL,
                   circuit_reopen_count = 0, retry_after_secs = NULL,
                   checked_at = datetime('now')",
                params![source_type, items_fetched, response_time_ms],
            )?;
        } else {
            // The hint is the LAST observation, not a running maximum: a 429
            // announcing an hour followed by a plain timeout means we no longer
            // have an announced cooldown, and pretending otherwise would park
            // a recovering source for an hour on stale information.
            let hint = retry_after_secs.map(|s| i64::try_from(s).unwrap_or(i64::MAX));
            conn.execute(
                "INSERT INTO source_health (source_type, status, last_error, error_count, consecutive_failures, retry_after_secs, checked_at)
                 VALUES (?1, 'error', ?2, 1, 1, ?3, datetime('now'))
                 ON CONFLICT(source_type) DO UPDATE SET
                   status = CASE WHEN consecutive_failures + 1 >= 5 THEN 'circuit_open' ELSE 'error' END,
                   last_error = ?2,
                   error_count = error_count + 1,
                   consecutive_failures = consecutive_failures + 1,
                   retry_after_secs = ?3,
                   checked_at = datetime('now')",
                params![source_type, error_msg.unwrap_or("Unknown error"), hint],
            )?;
        }

        Ok(())
    }

    /// Source health for every source the user reads.
    ///
    /// A source turned off in Settings (AD-054) keeps its `source_health` row
    /// frozen at its last fetch. That row is not a status of anything 4DA is
    /// reading, and its `items_fetched` must not count toward the frontend's
    /// cold-start gate, so it is left out here — through the shared
    /// [`enabled_source_sql`] predicate every source-item reader uses.
    pub fn get_source_health(&self) -> SqliteResult<Vec<SourceHealthRecord>> {
        let conn = self.read_conn();

        let mut stmt = conn.prepare(&format!(
            "SELECT source_type, status, last_success, last_error, error_count,
                    consecutive_failures, items_fetched, response_time_ms, checked_at
             FROM source_health WHERE {} ORDER BY source_type",
            enabled_source_sql("source_type"),
        ))?;

        let rows = stmt.query_map([], |row| {
            Ok(SourceHealthRecord {
                source_type: row.get(0)?,
                status: row.get(1)?,
                last_success: row.get(2)?,
                last_error: row.get(3)?,
                error_count: row.get(4)?,
                consecutive_failures: row.get(5)?,
                items_fetched: row.get(6)?,
                response_time_ms: row.get(7)?,
                checked_at: row.get(8)?,
            })
        })?;

        rows.collect()
    }

    /// Check if circuit breaker is open for a source (5+ consecutive failures).
    ///
    /// The cooldown ESCALATES. A fixed 10-minute half-open meant a source that
    /// is rate-limiting us — arXiv answers 429/503 with a `Retry-After` — got
    /// hammered every 10 minutes forever: fail 5×, park 10 min, fail 5× again,
    /// park 10 min again. Live on the founder instance 2026-09-07, arXiv had
    /// been cycling `circuit_open` on that loop indefinitely.
    ///
    /// Now each half-open that is NOT followed by a success lengthens the next
    /// cooldown — 10 min, then 60 min, then 6 h — and the server's announced
    /// `Retry-After` acts as a floor. One success resets the ladder.
    /// See [`circuit_cooldown_secs`].
    pub fn is_circuit_open(&self, source_type: &str) -> bool {
        let conn = self.conn.lock();
        let result = conn.query_row(
            "SELECT consecutive_failures, checked_at, circuit_reopen_count, retry_after_secs
             FROM source_health WHERE source_type = ?1",
            params![source_type],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        );
        match result {
            Ok((failures, checked_at, reopen_count, retry_after)) if failures >= 5 => {
                let cooldown_secs = circuit_cooldown_secs(reopen_count, retry_after);
                let stale = conn
                    .query_row(
                        "SELECT datetime(?1, ?2) <= datetime('now')",
                        params![checked_at, format!("+{cooldown_secs} seconds")],
                        |row| row.get::<_, bool>(0),
                    )
                    .unwrap_or(false);
                if stale {
                    // The reopen count is bumped HERE, at the half-open, not at
                    // the reopen: this is the moment we know the breaker is
                    // being released without having seen a success. A success
                    // (record_source_health) is the only thing that clears it.
                    if let Err(e) = conn.execute(
                        "UPDATE source_health
                         SET consecutive_failures = 0, status = 'error',
                             circuit_reopen_count = MIN(circuit_reopen_count + 1, ?2)
                         WHERE source_type = ?1",
                        params![source_type, MAX_CIRCUIT_REOPEN_TIER],
                    ) {
                        tracing::warn!(target: "4da::db", error = %e, source = source_type, "Failed to auto-reset circuit breaker");
                    }
                    tracing::info!(
                        target: "4da::health",
                        source = source_type,
                        cooldown_secs,
                        reopen_count,
                        "Circuit breaker half-open after escalating cooldown"
                    );
                    false
                } else {
                    true
                }
            }
            _ => false,
        }
    }

    /// Seconds left of the wait the source's server announced with its last
    /// rate-limit answer, or `None` when no such wait is running.
    ///
    /// [`Self::record_source_health`] stores the announcement
    /// (`retry_after_secs`) with the time of the failure; a success or a
    /// failure of another kind clears it. The circuit breaker reads it only
    /// after five failures in a row, and until then each cycle tried again
    /// inside the wait the server had named. On 2026-12-10..16 the GitHub
    /// Advisory source did that 38 times and was refused 37 times; its
    /// failures came in runs of at most three, so the breaker never opened.
    pub fn rate_limit_cooldown_remaining_secs(&self, source_type: &str) -> Option<i64> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT CAST(strftime('%s', checked_at) AS INTEGER) + retry_after_secs
                    - CAST(strftime('%s', 'now') AS INTEGER)
             FROM source_health
             WHERE source_type = ?1 AND retry_after_secs IS NOT NULL",
            params![source_type],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten()
        .filter(|remaining| *remaining > 0)
    }

    // ========================================================================
    // Per-Feed Health Tracking (circuit breaker per feed/channel/handle)
    // ========================================================================

    /// Record a successful fetch for a specific feed/channel/handle.
    /// Resets consecutive failures and closes the circuit.
    pub fn record_feed_success(&self, feed_origin: &str, source_type: &str) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO feed_health (feed_origin, source_type, total_successes, last_success_at, updated_at)
             VALUES (?1, ?2, 1, datetime('now'), datetime('now'))
             ON CONFLICT(feed_origin, source_type) DO UPDATE SET
               consecutive_failures = 0,
               total_successes = total_successes + 1,
               last_success_at = datetime('now'),
               circuit_open = 0,
               circuit_opened_at = NULL,
               circuit_reopen_count = 0,
               updated_at = datetime('now')",
            params![feed_origin, source_type],
        )?;
        Ok(())
    }

    /// Record a failed fetch for a specific feed/channel/handle.
    /// Opens the circuit after 5 consecutive failures.
    pub fn record_feed_failure(
        &self,
        feed_origin: &str,
        source_type: &str,
        error: &str,
    ) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO feed_health (feed_origin, source_type, consecutive_failures, total_failures, last_failure_at, last_error, updated_at)
             VALUES (?1, ?2, 1, 1, datetime('now'), ?3, datetime('now'))
             ON CONFLICT(feed_origin, source_type) DO UPDATE SET
               consecutive_failures = consecutive_failures + 1,
               total_failures = total_failures + 1,
               last_failure_at = datetime('now'),
               last_error = ?3,
               circuit_open = CASE WHEN consecutive_failures + 1 >= 5 THEN 1 ELSE circuit_open END,
               circuit_opened_at = CASE WHEN consecutive_failures + 1 >= 5 AND circuit_open = 0 THEN datetime('now') ELSE circuit_opened_at END,
               updated_at = datetime('now')",
            params![feed_origin, source_type, error],
        )?;
        Ok(())
    }

    /// Check if a specific feed's circuit breaker is open.
    /// Auto-resets after 30 minutes (half-open state).
    pub fn is_feed_circuit_open(&self, feed_origin: &str, source_type: &str) -> bool {
        let conn = self.conn.lock();
        let result = conn.query_row(
            "SELECT circuit_open, circuit_opened_at, circuit_reopen_count
             FROM feed_health WHERE feed_origin = ?1 AND source_type = ?2",
            params![feed_origin, source_type],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        );
        match result {
            Ok((1, Some(opened_at), reopen_count)) => {
                // Same ladder as the source-level breaker. A feed has no
                // Retry-After of its own — the header belongs to the HTTP
                // response the whole source shares — so the floor is None.
                let cooldown_secs = circuit_cooldown_secs(reopen_count, None);
                let stale = conn
                    .query_row(
                        "SELECT datetime(?1, ?2) <= datetime('now')",
                        params![opened_at, format!("+{cooldown_secs} seconds")],
                        |row| row.get::<_, bool>(0),
                    )
                    .unwrap_or(false);
                if stale {
                    let _ = conn.execute(
                        "UPDATE feed_health
                         SET circuit_open = 0, consecutive_failures = 0,
                             circuit_reopen_count = MIN(circuit_reopen_count + 1, ?3),
                             updated_at = datetime('now')
                         WHERE feed_origin = ?1 AND source_type = ?2",
                        params![feed_origin, source_type, MAX_CIRCUIT_REOPEN_TIER],
                    );
                    false
                } else {
                    true
                }
            }
            _ => false,
        }
    }

    /// Get health record for a specific feed.
    #[cfg(test)]
    pub(crate) fn get_feed_health(
        &self,
        feed_origin: &str,
        source_type: &str,
    ) -> Option<FeedHealth> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT feed_origin, source_type, consecutive_failures, total_successes, total_failures, last_success_at, last_failure_at, last_error, circuit_open
             FROM feed_health WHERE feed_origin = ?1 AND source_type = ?2",
            params![feed_origin, source_type],
            |row| {
                Ok(FeedHealth {
                    feed_origin: row.get(0)?,
                    source_type: row.get(1)?,
                    consecutive_failures: row.get(2)?,
                    total_successes: row.get(3)?,
                    total_failures: row.get(4)?,
                    last_success_at: row.get(5)?,
                    last_failure_at: row.get(6)?,
                    last_error: row.get(7)?,
                    circuit_open: row.get::<_, i64>(8)? != 0,
                })
            },
        )
        .ok()
    }

    /// Get all feed health records for a source type (for UI listing).
    pub fn get_all_feed_health(&self, source_type: &str) -> Vec<FeedHealth> {
        let conn = self.read_conn();
        let mut stmt = match conn.prepare(
            "SELECT feed_origin, source_type, consecutive_failures, total_successes, total_failures, last_success_at, last_failure_at, last_error, circuit_open
             FROM feed_health WHERE source_type = ?1 ORDER BY feed_origin",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };

        stmt.query_map(params![source_type], |row| {
            Ok(FeedHealth {
                feed_origin: row.get(0)?,
                source_type: row.get(1)?,
                consecutive_failures: row.get(2)?,
                total_successes: row.get(3)?,
                total_failures: row.get(4)?,
                last_success_at: row.get(5)?,
                last_failure_at: row.get(6)?,
                last_error: row.get(7)?,
                circuit_open: row.get::<_, i64>(8)? != 0,
            })
        })
        .ok()
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    /// Reset a feed's circuit breaker (manual user override).
    pub fn reset_feed_health(&self, feed_origin: &str, source_type: &str) -> SqliteResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE feed_health SET consecutive_failures = 0, circuit_open = 0, circuit_opened_at = NULL, updated_at = datetime('now') WHERE feed_origin = ?1 AND source_type = ?2",
            params![feed_origin, source_type],
        )?;
        Ok(())
    }

    /// Purge adapter-level entries from feed_health (`feed_origin =
    /// source_type`) that never recorded a success.
    ///
    /// A failed fetch records its failure at adapter level. For a source whose
    /// successes are recorded per feed (RSS, YouTube, Reddit, npm under `npm`)
    /// no success ever clears that row, so it counts as a failing feed for
    /// good: those are the phantoms.
    ///
    /// A row that has recorded a success is kept. For a source with a single
    /// endpoint the adapter-level row is its only one (its items name the
    /// source type as their origin: cve, osv, pypi, crates_io and others), and
    /// the blind-spot coverage reasons and the brief's freshness counts read
    /// it. The purge used to delete those too at every process start, and the
    /// next refresh wrote them back: about 810 purges on 2026-12-10..16, 702
    /// of them of the same four rows.
    pub fn purge_adapter_level_feed_health(&self) -> SqliteResult<usize> {
        let conn = self.conn.lock();
        let deleted = conn.execute(
            "DELETE FROM feed_health WHERE feed_origin = source_type AND total_successes = 0",
            [],
        )?;
        Ok(deleted)
    }

    /// Reset all feed health records (clear failures and circuit breakers).
    pub fn reset_all_feed_health(&self) -> SqliteResult<usize> {
        let conn = self.conn.lock();
        let updated = conn.execute(
            "UPDATE feed_health SET consecutive_failures = 0, circuit_open = 0, circuit_opened_at = NULL, updated_at = datetime('now') WHERE consecutive_failures > 0 OR circuit_open = 1",
            [],
        )?;
        Ok(updated)
    }

    /// Get feedback summary aggregated by topic for scoring boost.
    /// Results are cached until invalidated by a feedback write.
    pub fn get_feedback_topic_summary(&self) -> SqliteResult<Vec<FeedbackTopicSummary>> {
        // Check cache first
        {
            let cache = FEEDBACK_TOPIC_CACHE.lock().unwrap_or_else(|e| {
                tracing::warn!("FEEDBACK_TOPIC_CACHE mutex poisoned, recovering");
                e.into_inner()
            });
            if let Some(ref cached) = *cache {
                return Ok(cached.clone());
            }
        }
        let conn = self.conn.lock();

        let mut stmt = conn.prepare(
            "SELECT si.title, f.relevant
             FROM feedback f
             JOIN source_items si ON f.source_item_id = si.id
             WHERE f.created_at > datetime('now', '-30 days')
             ORDER BY f.created_at DESC
             LIMIT 500",
        )?;

        let rows: Vec<(String, bool)> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0))
            })?
            .filter_map(|r| match r {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::warn!("Row processing failed in db_sources: {e}");
                    None
                }
            })
            .collect();

        let mut topic_map: std::collections::HashMap<String, (i64, i64)> =
            std::collections::HashMap::new();
        for (title, relevant) in &rows {
            let words: Vec<String> = title
                .to_lowercase()
                .split_whitespace()
                .filter(|w| w.len() > 3)
                .filter(|w| {
                    ![
                        "the", "and", "for", "with", "that", "this", "from", "have", "been",
                        "will", "what", "when", "where", "which", "about", "into", "your", "more",
                        "some", "show",
                    ]
                    .contains(w)
                })
                .map(std::string::ToString::to_string)
                .collect();

            for word in words.into_iter().take(5) {
                let entry = topic_map.entry(word).or_insert((0, 0));
                if *relevant {
                    entry.0 += 1;
                } else {
                    entry.1 += 1;
                }
            }
        }

        let mut summaries: Vec<FeedbackTopicSummary> = topic_map
            .into_iter()
            .filter(|(_, (saves, dismissals))| saves + dismissals >= 2)
            .map(|(topic, (saves, dismissals))| FeedbackTopicSummary {
                topic,
                saves,
                dismissals,
                net_score: (saves as f64 - dismissals as f64) / (saves + dismissals) as f64,
            })
            .collect();

        summaries.sort_by(|a, b| {
            b.net_score
                .partial_cmp(&a.net_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Store in cache
        {
            let mut cache = FEEDBACK_TOPIC_CACHE.lock().unwrap_or_else(|e| {
                tracing::warn!("FEEDBACK_TOPIC_CACHE mutex poisoned, recovering");
                e.into_inner()
            });
            *cache = Some(summaries.clone());
        }

        Ok(summaries)
    }

    /// Count total feedback interactions (used for bootstrap mode detection)
    pub fn query_feedback_count(&self) -> SqliteResult<i64> {
        let conn = self.conn.lock();
        conn.query_row("SELECT COUNT(*) FROM feedback", [], |row| row.get(0))
    }

    // ========================================================================
    // Scoring Stats
    // ========================================================================

    /// Record scoring run statistics (rejection rate measurement)
    pub fn record_scoring_stats(
        &self,
        run_type: &str,
        total_scored: usize,
        relevant_count: usize,
        excluded_count: usize,
    ) -> SqliteResult<()> {
        if total_scored == 0 {
            return Ok(());
        }
        let rejection_rate = (total_scored - relevant_count) as f64 / total_scored as f64;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO scoring_stats (run_type, total_scored, relevant_count, excluded_count, rejection_rate)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                run_type,
                total_scored as i64,
                relevant_count as i64,
                excluded_count as i64,
                rejection_rate
            ],
        )?;
        info!(
            target: "4da::scoring",
            run_type,
            total_scored,
            relevant_count,
            rejection_rate = format!("{:.1}%", rejection_rate * 100.0),
            "Scoring stats recorded"
        );
        Ok(())
    }

    /// Persist necessity scores for items so MCP server can query them.
    /// Uses INSERT OR REPLACE (upsert) — safe to call repeatedly.
    pub fn persist_necessity_scores(
        &self,
        items: &[(u64, f32, Option<String>, Option<String>, Option<String>)],
    ) -> SqliteResult<()> {
        if items.is_empty() {
            return Ok(());
        }
        let conn = self.conn.lock();
        // Ensure table exists (graceful for pre-migration DBs)
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS item_necessity (
                source_item_id INTEGER PRIMARY KEY REFERENCES source_items(id),
                necessity_score REAL NOT NULL DEFAULT 0.0,
                necessity_reason TEXT,
                necessity_category TEXT,
                necessity_urgency TEXT,
                scored_at TEXT NOT NULL DEFAULT (datetime('now'))
            )",
        )?;
        // Explicit transaction — without this, each execute() autocommits
        // individually, causing 1000+ WAL writes for a typical scoring batch.
        // A single transaction reduces I/O by ~99%.
        let tx = conn.unchecked_transaction()?;
        {
            // Only for items that still have a row: one pruned between scoring
            // and this write has nothing left to describe, and a single orphan
            // used to fail the FK and roll back the whole batch.
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO item_necessity (source_item_id, necessity_score, necessity_reason, necessity_category, necessity_urgency, scored_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, datetime('now')
                 WHERE EXISTS (SELECT 1 FROM source_items WHERE id = ?1)",
            )?;
            for (id, score, reason, category, urgency) in items {
                let Ok(id) = i64::try_from(*id) else {
                    continue; // not a row id at all
                };
                stmt.execute(params![id, score, reason, category, urgency])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Get aggregate scoring stats (lifetime rejection rate)
    pub fn get_scoring_stats(&self) -> SqliteResult<ScoringStatsAggregate> {
        let conn = self.conn.lock();
        let (total_runs, total_scored, total_relevant): (i64, i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_scored), 0), COALESCE(SUM(relevant_count), 0)
                 FROM scoring_stats",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let lifetime_rejection_rate = if total_scored > 0 {
            (total_scored - total_relevant) as f64 / total_scored as f64
        } else {
            0.0
        };
        let last_run_rejection: Option<f64> = conn
            .query_row(
                "SELECT rejection_rate FROM scoring_stats ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(ScoringStatsAggregate {
            total_runs,
            total_scored,
            total_relevant,
            lifetime_rejection_rate,
            last_run_rejection_rate: last_run_rejection,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{circuit_cooldown_secs, MAX_CIRCUIT_REOPEN_TIER};
    use crate::test_utils::{insert_test_item, seed_embedding, test_db};
    use rusqlite::params;

    /// REGRESSION GUARD — the silent re-embed deadlock.
    ///
    /// `upgrade_pending_to_complete` used `INSERT OR REPLACE INTO source_vec`.
    /// `source_vec` is a sqlite-vec `vec0` VIRTUAL table, which does not support
    /// replace semantics — and every other write path in this file already knew
    /// that: `upsert_source_item` uses `INSERT OR REPLACE` for the FTS5 table but
    /// deliberately `UPDATE`/`INSERT` for `source_vec`, in the same transaction.
    ///
    /// Because the upsert already created a `source_vec` row for every item, the
    /// re-embed path ALWAYS took the replace branch and ALWAYS failed — silently,
    /// because the caller discards the result via `.is_ok()`.
    ///
    /// Live evidence (2026-07-26): 624 retry cycles logged, 0 upgrades ever; 887
    /// items stuck `pending` since 2026-04-26, holding embeddings of superseded
    /// content and excluded from the content graph. Content enrichment kept
    /// feeding the queue (~15/day) so it grew monotonically.
    ///
    /// Must FAIL before the fix and pass after.
    #[test]
    fn upgrade_pending_to_complete_works_when_vec_row_already_exists() {
        let db = test_db();
        let original = seed_embedding("hn:reembed-original");
        let id = db
            .upsert_source_item(
                "hackernews",
                "reembed-1",
                None,
                "Title only",
                "thin",
                &original,
            )
            .expect("upsert");

        // Enrichment path: content changed, so the item is queued for re-embed
        // (mirrors `update_enriched_content`). The source_vec row already exists.
        {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE source_items SET embedding_status = 'pending', embed_text = 'much richer body text' WHERE id = ?1",
                rusqlite::params![id],
            )
            .expect("queue re-embed");
        }

        let refreshed = seed_embedding("hn:reembed-refreshed");
        db.upgrade_pending_to_complete(id, &refreshed)
            .expect("re-embed MUST complete for an item that already has a source_vec row");

        let status: String = {
            let conn = db.conn.lock();
            conn.query_row(
                "SELECT embedding_status FROM source_items WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .expect("read status")
        };
        assert_eq!(
            status, "complete",
            "a successfully re-embedded item must leave the pending queue"
        );
    }

    /// Tightening T1 (2026-08-25): the differential selection keys on CHANGE,
    /// not on touch. A bare `touch_source_item` (what every fetch cycle does
    /// to all re-seen cached items) must NOT re-select an item; a tags/
    /// engagement refresh MUST (the UGC escape hatch depends on it); and a
    /// newly created item selects via `created_at`. Under the old
    /// `last_seen > since` predicate the touched item WAS selected every
    /// cycle — that is the ~500-items-scored-per-cycle bug this closes.
    #[test]
    fn differential_selects_change_not_touch() {
        let db = test_db();
        let touched = insert_test_item(&db, "hackernews", "diff-touch", "Touched", "x");
        let refreshed = insert_test_item(&db, "hackernews", "diff-tags", "Tags refreshed", "x");
        let created = insert_test_item(&db, "hackernews", "diff-new", "Newly created", "x");

        // Backdate the two cached items to before the watermark; `created`
        // keeps its insert-time created_at (after the watermark).
        {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE source_items SET created_at = '2020-01-01 00:00:00',
                                         last_seen = '2020-01-02 00:00:00'
                 WHERE id IN (?1, ?2)",
                rusqlite::params![touched, refreshed],
            )
            .unwrap();
        }

        // The fetch path re-sees both cached items: both touched, one also
        // gets an engagement/tags refresh.
        db.touch_source_item("hackernews", "diff-touch").unwrap();
        db.touch_source_item("hackernews", "diff-tags").unwrap();
        db.update_source_item_tags("hackernews", "diff-tags", r#"{"score":42}"#)
            .unwrap();

        let since = "2024-01-01 00:00:00";
        let selected: Vec<i64> = db
            .get_items_since_timestamp(since, 10)
            .unwrap()
            .iter()
            .map(|i| i.id)
            .collect();
        assert!(
            !selected.contains(&touched),
            "a bare touch must NOT re-select an unchanged item (touch != change)"
        );
        assert!(
            selected.contains(&refreshed),
            "a tags/engagement refresh MUST re-select the item"
        );
        assert!(
            selected.contains(&created),
            "an item created after the watermark selects via created_at"
        );
        assert_eq!(selected.len(), 2, "exactly the changed + new items");
    }

    /// Every content-change writer stamps `content_updated_at`; the bare
    /// touch never does. (The differential predicate above is only as honest
    /// as its writers.)
    #[test]
    fn content_writers_stamp_content_updated_at() {
        let db = test_db();
        let changed_at = |id: i64| -> Option<String> {
            let conn = db.conn.lock();
            conn.query_row(
                "SELECT content_updated_at FROM source_items WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .unwrap()
        };

        // INSERT arm: no stamp — a new item enters the differential via
        // created_at, and NULL keeps "never changed since ingest" true.
        let emb = seed_embedding("rss:cw1");
        db.batch_upsert_source_items(&[batch_tuple("cw1", None, &emb)])
            .unwrap();
        let id = {
            let conn = db.conn.lock();
            conn.query_row(
                "SELECT id FROM source_items WHERE source_type = 'rss' AND source_id = 'cw1'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
        };
        assert!(changed_at(id).is_none(), "insert arm must not stamp");

        // Bare touch: still no stamp.
        db.touch_source_item("rss", "cw1").unwrap();
        assert!(changed_at(id).is_none(), "touch must not stamp");

        // Batch-upsert UPDATE arm, IDENTICAL content: must NOT stamp. Same
        // content_hash means nothing changed; stamping here would turn
        // "changed" back into "seen" (the live 2026-08-25 regression, where
        // 700 items/cycle looked changed while only 172 had arrived).
        db.batch_upsert_source_items(&[batch_tuple("cw1", None, &emb)])
            .unwrap();
        assert!(
            changed_at(id).is_none(),
            "re-ingesting identical content must NOT stamp"
        );

        // Batch-upsert UPDATE arm, DIFFERENT content: stamps.
        let mut changed_tuple = batch_tuple("cw1", None, &emb);
        changed_tuple.4 = "a genuinely different body".to_string();
        changed_tuple.5 = seed_embedding("rss:cw1:v2");
        db.batch_upsert_source_items(&[changed_tuple]).unwrap();
        assert!(
            changed_at(id).is_some(),
            "batch-upsert UPDATE arm must stamp when the content really changed"
        );

        // Enrichment: stamps.
        let enriched = insert_test_item(&db, "rss", "cw2", "To enrich", "thin");
        assert!(changed_at(enriched).is_none());
        db.update_enriched_content(enriched, "much richer body", "hash2", "embed text")
            .unwrap();
        assert!(
            changed_at(enriched).is_some(),
            "content enrichment must stamp"
        );

        // Embedding upgrade (pending → complete): stamps.
        let upgraded = insert_test_item(&db, "rss", "cw3", "Pending embed", "x");
        {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE source_items SET embedding_status = 'pending', content_updated_at = NULL
                 WHERE id = ?1",
                rusqlite::params![upgraded],
            )
            .unwrap();
        }
        db.upgrade_pending_to_complete(upgraded, &seed_embedding("rss:cw3:v2"))
            .unwrap();
        assert!(
            changed_at(upgraded).is_some(),
            "embedding upgrade must stamp"
        );
    }

    /// The live 2026-08-25 regression, pinned: the fetch path refreshes tags on
    /// EVERY re-seen item to capture engagement, so stamping unconditionally
    /// made every re-see look like a change — the differential kept selecting
    /// its full cap (700 items "changed" in a cycle that ingested 172). Only a
    /// real value difference is a change.
    #[test]
    fn tags_refresh_stamps_only_when_the_value_changes() {
        let db = test_db();
        let id = insert_test_item(&db, "mastodon", "tg1", "A toot", "body");
        let changed_at = |id: i64| -> Option<String> {
            let conn = db.conn.lock();
            conn.query_row(
                "SELECT content_updated_at FROM source_items WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get::<_, Option<String>>(0),
            )
            .unwrap()
        };

        // First write of engagement: a real change.
        db.update_source_item_tags("mastodon", "tg1", r#"{"score":3}"#)
            .unwrap();
        let first = changed_at(id);
        assert!(first.is_some(), "first engagement write is a change");

        // Re-see with IDENTICAL counts: not a change — timestamp must not move.
        db.update_source_item_tags("mastodon", "tg1", r#"{"score":3}"#)
            .unwrap();
        assert_eq!(
            changed_at(id),
            first,
            "an unchanged tags refresh must not restamp"
        );

        // Engagement actually grew: a change again.
        db.update_source_item_tags("mastodon", "tg1", r#"{"score":9}"#)
            .unwrap();
        let tags: Option<String> = {
            let conn = db.conn.lock();
            conn.query_row(
                "SELECT tags FROM source_items WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(tags.as_deref(), Some(r#"{"score":9}"#), "tags still write");
        assert!(
            changed_at(id).is_some(),
            "grown engagement re-enters the differential"
        );
    }

    /// The rolling freshness refresh picks the stalest-scored items of the
    /// recent window first, and ROTATES: once a batch is scored (stamped),
    /// the next round picks the next-stalest slice instead of the same items.
    #[test]
    fn freshness_batch_orders_stalest_first_and_rotates() {
        let db = test_db();
        let never = insert_test_item(&db, "hackernews", "fr-never", "Never scored", "x");
        let oldest = insert_test_item(&db, "hackernews", "fr-old", "Scored long ago", "x");
        let recent = insert_test_item(&db, "hackernews", "fr-recent", "Scored recently", "x");
        let outside = insert_test_item(&db, "hackernews", "fr-outside", "Out of window", "x");
        {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE source_items SET scored_at = '2026-01-01 00:00:00' WHERE id = ?1",
                rusqlite::params![oldest],
            )
            .unwrap();
            conn.execute(
                "UPDATE source_items SET scored_at = '2026-06-01 00:00:00' WHERE id = ?1",
                rusqlite::params![recent],
            )
            .unwrap();
            conn.execute(
                "UPDATE source_items SET last_seen = '2020-01-01 00:00:00' WHERE id = ?1",
                rusqlite::params![outside],
            )
            .unwrap();
        }

        let first: Vec<i64> = db
            .get_freshness_refresh_batch(168, 2)
            .unwrap()
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            first,
            vec![never, oldest],
            "stalest first: never-stamped (NULL → 1970) before the oldest stamp; \
             the out-of-window item excluded"
        );

        // The cycle scores the batch — every scoring path stamps scored_at
        // (mark_items_scored_version covers zero-evidence items too).
        db.mark_items_scored_version(&[never, oldest], crate::scoring::PIPELINE_VERSION)
            .unwrap();

        let second: Vec<i64> = db
            .get_freshness_refresh_batch(168, 1)
            .unwrap()
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            second,
            vec![recent],
            "after scoring, the just-evaluated items rotate to the back and the \
             next-stalest item is picked instead"
        );
    }

    #[test]
    fn test_upsert_source_item_insert_and_update() {
        let db = test_db();
        let emb = seed_embedding("hn:42");

        // Insert
        let id1 = db
            .upsert_source_item("hackernews", "42", None, "Original Title", "content", &emb)
            .unwrap();
        assert!(id1 > 0);

        // Verify original title
        let item = db.get_source_item("hackernews", "42").unwrap().unwrap();
        assert_eq!(item.title, "Original Title");

        // Update with same source_type + source_id
        let id2 = db
            .upsert_source_item(
                "hackernews",
                "42",
                None,
                "Updated Title",
                "new content",
                &emb,
            )
            .unwrap();
        assert_eq!(
            id1, id2,
            "Upsert should return same id for same source_type+source_id"
        );

        // Verify title changed
        let item = db.get_source_item("hackernews", "42").unwrap().unwrap();
        assert_eq!(item.title, "Updated Title");
    }

    #[test]
    fn test_upsert_duplicate_source_id() {
        let db = test_db();
        let emb = seed_embedding("reddit:abc");

        let id1 = db
            .upsert_source_item("reddit", "abc", None, "Title A", "content a", &emb)
            .unwrap();
        let id2 = db
            .upsert_source_item("reddit", "abc", None, "Title B", "content b", &emb)
            .unwrap();

        assert_eq!(
            id1, id2,
            "Same source_type+source_id should return same row id"
        );
        assert_eq!(db.total_item_count().unwrap(), 1);
    }

    /// Batch-upsert tuple helper for published_at tests.
    fn batch_tuple(
        source_id: &str,
        published_at: Option<&str>,
        emb: &[f32],
    ) -> (
        String,
        String,
        Option<String>,
        String,
        String,
        Vec<f32>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) {
        (
            "rss".to_string(),
            source_id.to_string(),
            None,
            format!("Item {source_id}"),
            "content".to_string(),
            emb.to_vec(),
            "en".to_string(),
            None,
            None,
            None,
            None,
            published_at.map(String::from),
        )
    }

    #[test]
    fn test_published_at_persists_and_reads_back() {
        let db = test_db();
        let emb = seed_embedding("rss:pub1");
        db.batch_upsert_source_items(&[batch_tuple("pub1", Some("2023-05-01 10:00:00"), &emb)])
            .unwrap();
        let item = db.get_source_item("rss", "pub1").unwrap().unwrap();
        let pub_at = item.published_at.expect("published_at should round-trip");
        assert_eq!(
            pub_at.format("%Y-%m-%d %H:%M:%S").to_string(),
            "2023-05-01 10:00:00"
        );
    }

    #[test]
    fn test_published_at_never_regresses_on_reupsert() {
        // A feed re-serving the same entry (the last_seen refresh mechanism)
        // must not overwrite the original publication date — first non-null wins.
        let db = test_db();
        let emb = seed_embedding("rss:pub2");
        db.batch_upsert_source_items(&[batch_tuple("pub2", Some("2023-05-01 10:00:00"), &emb)])
            .unwrap();
        db.batch_upsert_source_items(&[batch_tuple("pub2", Some("2026-07-14 00:00:00"), &emb)])
            .unwrap();
        let item = db.get_source_item("rss", "pub2").unwrap().unwrap();
        assert_eq!(
            item.published_at.unwrap().format("%Y-%m-%d").to_string(),
            "2023-05-01",
            "re-upsert must keep the original publication date"
        );
    }

    // ========================================================================
    // Source circuit breaker — escalating cooldown
    //
    // The 10-minute source breaker shipped with NO direct test, which is how a
    // source could sit in a circuit_open/reset loop indefinitely (arXiv, live
    // on the founder instance 2026-09-07) without anything failing.
    // ========================================================================

    /// Drive a source to the 5-consecutive-failure threshold that opens the circuit.
    fn open_the_circuit(db: &crate::db::Database, source: &str, retry_after: Option<u64>) {
        for _ in 0..5 {
            db.record_source_health(source, false, 0, 0, Some("boom"), retry_after)
                .unwrap();
        }
    }

    /// Backdate `checked_at` so the cooldown arithmetic sees elapsed time.
    fn age_health_row(db: &crate::db::Database, source: &str, minutes: i64) {
        db.conn
            .lock()
            .execute(
                "UPDATE source_health SET checked_at = datetime('now', ?2) WHERE source_type = ?1",
                params![source, format!("-{minutes} minutes")],
            )
            .unwrap();
    }

    fn reopen_count(db: &crate::db::Database, source: &str) -> i64 {
        db.conn
            .lock()
            .query_row(
                "SELECT circuit_reopen_count FROM source_health WHERE source_type = ?1",
                params![source],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn circuit_opens_at_five_failures_and_half_opens_after_ten_minutes() {
        let db = test_db();
        open_the_circuit(&db, "arxiv", None);

        assert!(
            db.is_circuit_open("arxiv"),
            "5 failures must open the circuit"
        );

        // NEGATIVE TEST: the escalation must not park a first-time failure.
        // Nine minutes in, still open; at eleven, the first tier has elapsed.
        age_health_row(&db, "arxiv", 9);
        assert!(
            db.is_circuit_open("arxiv"),
            "must stay open inside the 10-minute first tier"
        );

        age_health_row(&db, "arxiv", 11);
        assert!(
            !db.is_circuit_open("arxiv"),
            "first tier is 10 minutes — must half-open at 11"
        );
        assert_eq!(
            reopen_count(&db, "arxiv"),
            1,
            "a half-open without a success advances the ladder"
        );
    }

    #[test]
    fn circuit_cooldown_escalates_when_reopened_without_a_success() {
        let db = test_db();

        // First open -> half-open after 10 minutes.
        open_the_circuit(&db, "arxiv", None);
        age_health_row(&db, "arxiv", 11);
        assert!(!db.is_circuit_open("arxiv"));

        // It fails again without ever succeeding: the circuit reopens on tier 1.
        open_the_circuit(&db, "arxiv", None);
        assert!(db.is_circuit_open("arxiv"));

        age_health_row(&db, "arxiv", 11);
        assert!(
            db.is_circuit_open("arxiv"),
            "the SECOND open must NOT half-open at 11 minutes — this is the \
             10-minute hammering loop the escalation exists to stop"
        );

        age_health_row(&db, "arxiv", 61);
        assert!(
            !db.is_circuit_open("arxiv"),
            "second tier is 60 minutes — must half-open at 61"
        );
        assert_eq!(reopen_count(&db, "arxiv"), 2);

        // Third open sits on the 6-hour cap.
        open_the_circuit(&db, "arxiv", None);
        age_health_row(&db, "arxiv", 61);
        assert!(
            db.is_circuit_open("arxiv"),
            "third open is on the 6-hour tier, not 60 minutes"
        );
        age_health_row(&db, "arxiv", 6 * 60 + 1);
        assert!(
            !db.is_circuit_open("arxiv"),
            "6-hour cap must eventually release"
        );
        assert_eq!(
            reopen_count(&db, "arxiv"),
            MAX_CIRCUIT_REOPEN_TIER,
            "the stored tier saturates rather than growing without bound"
        );
    }

    #[test]
    fn a_success_resets_the_escalation_to_the_ten_minute_tier() {
        let db = test_db();

        open_the_circuit(&db, "arxiv", None);
        age_health_row(&db, "arxiv", 11);
        assert!(!db.is_circuit_open("arxiv"));
        assert_eq!(reopen_count(&db, "arxiv"), 1);

        // One good fetch wipes the ladder — the escalation measures reopens
        // WITHOUT an intervening success, not lifetime failures.
        db.record_source_health("arxiv", true, 10, 50, None, None)
            .unwrap();
        assert_eq!(reopen_count(&db, "arxiv"), 0);

        open_the_circuit(&db, "arxiv", None);
        age_health_row(&db, "arxiv", 11);
        assert!(
            !db.is_circuit_open("arxiv"),
            "after a success the source is back on the 10-minute tier"
        );
    }

    #[test]
    fn a_stored_retry_after_larger_than_the_tier_is_honoured() {
        let db = test_db();

        // The server asked for two hours; tier 0 is ten minutes. The
        // announcement wins — knocking at 11 minutes is what gets us banned.
        open_the_circuit(&db, "arxiv", Some(2 * 60 * 60));
        age_health_row(&db, "arxiv", 11);
        assert!(
            db.is_circuit_open("arxiv"),
            "an announced 2h cooldown must outrank the 10-minute tier"
        );

        age_health_row(&db, "arxiv", 121);
        assert!(
            !db.is_circuit_open("arxiv"),
            "the circuit must release once the announced window elapses"
        );
    }

    #[test]
    fn a_stored_retry_after_smaller_than_the_tier_does_not_shorten_it() {
        // NEGATIVE TEST: Retry-After is a FLOOR, not an override. A server
        // asking for 30s must not talk a repeatedly-failing source out of its
        // escalated cooldown.
        let db = test_db();
        open_the_circuit(&db, "arxiv", Some(30));
        age_health_row(&db, "arxiv", 5);
        assert!(
            db.is_circuit_open("arxiv"),
            "a 30s announcement must not undercut the 10-minute tier"
        );
    }

    #[test]
    fn circuit_stays_closed_below_the_failure_threshold() {
        // NEGATIVE TEST: what the breaker does NOT block.
        let db = test_db();
        for _ in 0..4 {
            db.record_source_health("arxiv", false, 0, 0, Some("boom"), None)
                .unwrap();
        }
        assert!(
            !db.is_circuit_open("arxiv"),
            "4 failures must leave the circuit closed"
        );
        assert!(
            !db.is_circuit_open("never-seen"),
            "an unknown source has no open circuit"
        );
    }

    #[test]
    fn cooldown_ladder_tiers_and_floor() {
        assert_eq!(circuit_cooldown_secs(0, None), 10 * 60);
        assert_eq!(circuit_cooldown_secs(1, None), 60 * 60);
        assert_eq!(circuit_cooldown_secs(2, None), 6 * 60 * 60);
        // Saturates rather than panicking on an out-of-range stored value.
        assert_eq!(circuit_cooldown_secs(99, None), 6 * 60 * 60);
        assert_eq!(circuit_cooldown_secs(-1, None), 10 * 60);
        // Announced cooldown is a floor, never a ceiling.
        assert_eq!(circuit_cooldown_secs(0, Some(3600)), 3600);
        assert_eq!(circuit_cooldown_secs(2, Some(3600)), 6 * 60 * 60);
        assert_eq!(circuit_cooldown_secs(0, Some(-5)), 10 * 60);
    }

    #[test]
    fn test_analysis_window_excludes_stale_published_items() {
        // The "TypeScript 5.1 Beta" leak: an old article a feed keeps serving
        // has fresh last_seen forever but a 2023 publication date — it must NOT
        // enter the analysis window. An item with no published_at falls back to
        // created_at (fresh insert => in-window).
        let db = test_db();
        let emb_old = seed_embedding("rss:stale");
        let emb_new = seed_embedding("rss:fresh");
        db.batch_upsert_source_items(&[
            batch_tuple("stale", Some("2023-05-01 10:00:00"), &emb_old),
            batch_tuple("fresh", None, &emb_new),
        ])
        .unwrap();

        let items = db.get_items_balanced_by_source(48, 100, 100).unwrap();
        let ids: Vec<&str> = items.iter().map(|i| i.source_id.as_str()).collect();
        assert!(
            ids.contains(&"fresh"),
            "no-published-date item falls back to created_at (fresh) and stays in-window"
        );
        assert!(
            !ids.contains(&"stale"),
            "stale-published item must be excluded despite fresh last_seen"
        );
    }

    #[test]
    fn test_get_sources_info_empty_db() {
        let db = test_db();
        let sources = db.get_all_sources().unwrap();
        assert!(
            sources.is_empty(),
            "Empty DB should have no registered sources"
        );
    }

    #[test]
    fn test_record_and_get_source_health() {
        let db = test_db();

        // Record a healthy fetch
        db.record_source_health("hackernews", true, 25, 150, None, None)
            .unwrap();

        let health = db.get_source_health().unwrap();
        assert_eq!(health.len(), 1);
        assert_eq!(health[0].source_type, "hackernews");
        assert_eq!(health[0].status, "healthy");
        assert_eq!(health[0].items_fetched, 25);
        assert_eq!(health[0].consecutive_failures, 0);

        // Record an error
        db.record_source_health("hackernews", false, 0, 0, Some("timeout"), None)
            .unwrap();

        let health = db.get_source_health().unwrap();
        assert_eq!(health.len(), 1);
        assert_eq!(health[0].status, "error");
        assert_eq!(health[0].consecutive_failures, 1);
        assert_eq!(health[0].last_error.as_deref(), Some("timeout"));

        // A later successful check must clear the stale error text — a
        // 'healthy' row still carrying the old failure is a contradiction
        // (observed live 2026-08-31). error_count stays cumulative.
        db.record_source_health("hackernews", true, 10, 90, None, None)
            .unwrap();

        let health = db.get_source_health().unwrap();
        assert_eq!(health.len(), 1);
        assert_eq!(health[0].status, "healthy");
        assert_eq!(
            health[0].last_error, None,
            "success must reset last_error to NULL"
        );
        assert_eq!(health[0].consecutive_failures, 0);
        assert_eq!(health[0].error_count, 1, "cumulative history is kept");
    }

    /// A turned-off interest's frozen health row is not returned (its stale
    /// `items_fetched` fed the cold-start gate); stack sources, enabled
    /// interests and never-registered sources are. Turning it back on brings
    /// the row back.
    #[test]
    fn test_source_health_lists_only_enabled_sources() {
        let db = test_db();
        db.register_source("osv", "OSV").unwrap(); // stack: on by default
        db.register_source("hackernews", "Hacker News").unwrap(); // interest: off by default
        db.set_source_enabled("reddit", "Reddit", true).unwrap(); // interest turned on
        for (source, count) in [
            ("osv", 7),
            ("hackernews", 112),
            ("reddit", 16),
            ("unregistered_source", 3),
        ] {
            db.record_source_health(source, true, count, 10, None, None)
                .unwrap();
        }

        let listed: Vec<(String, i64)> = db
            .get_source_health()
            .unwrap()
            .into_iter()
            .map(|r| (r.source_type, r.items_fetched))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("osv".to_string(), 7),
                ("reddit".to_string(), 16),
                ("unregistered_source".to_string(), 3),
            ],
            "the turned-off interest (hackernews) must not be listed"
        );

        db.set_source_enabled("hackernews", "Hacker News", true)
            .unwrap();
        let types: Vec<String> = db
            .get_source_health()
            .unwrap()
            .into_iter()
            .map(|r| r.source_type)
            .collect();
        assert!(types.contains(&"hackernews".to_string()));
        assert_eq!(types.len(), 4);
    }

    #[test]
    fn test_record_feedback_positive_and_negative() {
        let db = test_db();
        let id = insert_test_item(&db, "hackernews", "fb_1", "Feedback Test", "Some content");

        // Record positive feedback
        db.record_feedback(id, true).unwrap();
        assert_eq!(db.query_feedback_count().unwrap(), 1);

        // Record negative feedback
        db.record_feedback(id, false).unwrap();
        assert_eq!(db.query_feedback_count().unwrap(), 2);
    }

    // ------------------------------------------------------------------------
    // Balanced-by-source query tests — prove we fix the "community floods
    // the chapters" bug that left Security/News/Research at 0/0.
    // ------------------------------------------------------------------------

    #[test]
    fn test_balanced_query_prevents_high_volume_source_starvation() {
        let db = test_db();

        // Simulate realistic volumes:
        //   Reddit (community): 100 items
        //   Lobsters (community): 80 items
        //   CVE (security): 5 items
        //   ArXiv (research): 3 items
        //   Npm (package_registry): 2 items
        for i in 0..100 {
            insert_test_item(
                &db,
                "reddit",
                &format!("r_{i}"),
                &format!("Reddit item {i}"),
                "content",
            );
        }
        for i in 0..80 {
            insert_test_item(
                &db,
                "lobsters",
                &format!("l_{i}"),
                &format!("Lobsters item {i}"),
                "content",
            );
        }
        for i in 0..5 {
            insert_test_item(
                &db,
                "cve",
                &format!("cve_{i}"),
                &format!("CVE-2026-{i:04}"),
                "content",
            );
        }
        for i in 0..3 {
            insert_test_item(
                &db,
                "arxiv",
                &format!("a_{i}"),
                &format!("arXiv paper {i}"),
                "content",
            );
        }
        for i in 0..2 {
            insert_test_item(
                &db,
                "npm_registry",
                &format!("n_{i}"),
                &format!("npm release {i}"),
                "content",
            );
        }

        // OLD behavior: get_items_since_hours with limit 50 would return
        // ~45 reddit + 5 lobsters and zero from CVE/arXiv/npm.
        let naive = db.get_items_since_hours(168, 50).unwrap();
        let naive_sources: std::collections::HashSet<&str> =
            naive.iter().map(|i| i.source_type.as_str()).collect();
        // Not asserting exact breakdown on naive — we just want to prove the
        // balanced version is better.

        // NEW behavior: balanced query with per-source cap of 10, overall 50
        let balanced = db.get_items_balanced_by_source(168, 10, 50).unwrap();
        let balanced_sources: std::collections::HashSet<&str> =
            balanced.iter().map(|i| i.source_type.as_str()).collect();

        // EVERY source that has items must be represented
        assert!(
            balanced_sources.contains("reddit"),
            "Balanced query must include reddit"
        );
        assert!(
            balanced_sources.contains("lobsters"),
            "Balanced query must include lobsters"
        );
        assert!(
            balanced_sources.contains("cve"),
            "Balanced query must include cve (was starved in naive query)"
        );
        assert!(
            balanced_sources.contains("arxiv"),
            "Balanced query must include arxiv (was starved in naive query)"
        );
        assert!(
            balanced_sources.contains("npm_registry"),
            "Balanced query must include npm_registry (was starved in naive query)"
        );

        // Balanced must be at least as source-diverse as naive
        assert!(
            balanced_sources.len() >= naive_sources.len(),
            "Balanced query must never be LESS diverse than naive query"
        );

        // Per-source cap must be respected
        let reddit_count = balanced
            .iter()
            .filter(|i| i.source_type == "reddit")
            .count();
        assert!(
            reddit_count <= 10,
            "Reddit count {reddit_count} exceeded per-source cap of 10"
        );
        let lobsters_count = balanced
            .iter()
            .filter(|i| i.source_type == "lobsters")
            .count();
        assert!(
            lobsters_count <= 10,
            "Lobsters count {lobsters_count} exceeded per-source cap of 10"
        );

        // Overall limit must be respected
        assert!(balanced.len() <= 50, "Overall limit of 50 exceeded");
    }

    #[test]
    fn test_balanced_query_handles_single_source() {
        let db = test_db();

        for i in 0..20 {
            insert_test_item(
                &db,
                "hackernews",
                &format!("h_{i}"),
                &format!("HN item {i}"),
                "content",
            );
        }

        let balanced = db.get_items_balanced_by_source(168, 5, 50).unwrap();
        // Single source should still respect per_source_cap
        assert_eq!(balanced.len(), 5);
        assert!(balanced.iter().all(|i| i.source_type == "hackernews"));
    }

    #[test]
    fn test_balanced_query_empty_db_returns_empty() {
        let db = test_db();
        let balanced = db.get_items_balanced_by_source(168, 10, 50).unwrap();
        assert!(balanced.is_empty());
    }

    #[test]
    fn test_get_items_tiered_now_returns_diverse_sources() {
        let db = test_db();

        // High volume community source
        for i in 0..500 {
            insert_test_item(
                &db,
                "reddit",
                &format!("r_{i}"),
                &format!("Reddit item {i}"),
                "content",
            );
        }
        // Low volume security source
        for i in 0..3 {
            insert_test_item(
                &db,
                "cve",
                &format!("cve_{i}"),
                &format!("CVE-2026-{i:04}"),
                "content",
            );
        }

        // get_items_tiered now routes through balanced
        let items = db.get_items_tiered(168, 1000).unwrap();
        let sources: std::collections::HashSet<&str> =
            items.iter().map(|i| i.source_type.as_str()).collect();

        assert!(
            sources.contains("cve"),
            "get_items_tiered must include CVE items even when Reddit has 500 items"
        );
    }

    // ========================================================================
    // Per-Feed Health Tests
    // ========================================================================

    #[test]
    fn test_feed_health_success_resets_failures() {
        let db = test_db();
        db.record_feed_failure("https://example.com/feed", "rss", "timeout")
            .unwrap();
        db.record_feed_failure("https://example.com/feed", "rss", "timeout")
            .unwrap();

        let health = db
            .get_feed_health("https://example.com/feed", "rss")
            .unwrap();
        assert_eq!(health.consecutive_failures, 2);

        db.record_feed_success("https://example.com/feed", "rss")
            .unwrap();

        let health = db
            .get_feed_health("https://example.com/feed", "rss")
            .unwrap();
        assert_eq!(health.consecutive_failures, 0);
        assert!(!health.circuit_open);
        assert_eq!(health.total_successes, 1);
        assert_eq!(health.total_failures, 2);
    }

    #[test]
    fn test_feed_circuit_opens_after_5_failures() {
        let db = test_db();
        for _ in 0..5 {
            db.record_feed_failure("https://bad.com/feed", "rss", "connection refused")
                .unwrap();
        }

        let health = db.get_feed_health("https://bad.com/feed", "rss").unwrap();
        assert!(health.circuit_open);
        assert_eq!(health.consecutive_failures, 5);
        assert!(db.is_feed_circuit_open("https://bad.com/feed", "rss"));
    }

    #[test]
    fn test_feed_health_independent_per_feed() {
        let db = test_db();
        db.record_feed_failure("https://bad.com/feed", "rss", "error")
            .unwrap();
        db.record_feed_success("https://good.com/feed", "rss")
            .unwrap();

        let bad = db.get_feed_health("https://bad.com/feed", "rss").unwrap();
        assert_eq!(bad.consecutive_failures, 1);

        let good = db.get_feed_health("https://good.com/feed", "rss").unwrap();
        assert_eq!(good.consecutive_failures, 0);
    }

    #[test]
    fn test_get_all_feed_health_filters_by_type() {
        let db = test_db();
        db.record_feed_success("https://feed1.com", "rss").unwrap();
        db.record_feed_success("UCtest123", "youtube").unwrap();

        let rss_health = db.get_all_feed_health("rss");
        assert_eq!(rss_health.len(), 1);
        assert_eq!(rss_health[0].feed_origin, "https://feed1.com");

        let yt_health = db.get_all_feed_health("youtube");
        assert_eq!(yt_health.len(), 1);
    }

    /// A refresh writes an adapter-level row for every single-endpoint source
    /// (cve, osv, pypi, crates_io). The start-up purge must leave it: the
    /// blind-spot coverage reasons and the brief's freshness counts read it.
    #[test]
    fn the_purge_keeps_an_adapter_row_that_has_succeeded() {
        let db = test_db();
        db.record_feed_success("cve", "cve").unwrap();
        db.record_feed_failure("cve", "cve", "rate limited")
            .unwrap();
        db.record_feed_success("npm", "npm_registry").unwrap();
        // A multi-feed source failing as a whole: recorded at adapter level,
        // where no per-feed success can clear it.
        db.record_feed_failure("rss", "rss", "timeout").unwrap();
        db.record_feed_success("https://example.com/feed", "rss")
            .unwrap();

        assert_eq!(db.purge_adapter_level_feed_health().unwrap(), 1);
        assert!(db.get_feed_health("cve", "cve").is_some());
        assert!(db.get_feed_health("npm", "npm_registry").is_some());
        assert!(db
            .get_feed_health("https://example.com/feed", "rss")
            .is_some());
        assert!(db.get_feed_health("rss", "rss").is_none());
        assert_eq!(
            db.purge_adapter_level_feed_health().unwrap(),
            0,
            "the next start finds nothing to purge"
        );
    }

    #[test]
    fn test_reset_feed_health() {
        let db = test_db();
        for _ in 0..5 {
            db.record_feed_failure("https://bad.com/feed", "rss", "error")
                .unwrap();
        }
        assert!(db.is_feed_circuit_open("https://bad.com/feed", "rss"));

        db.reset_feed_health("https://bad.com/feed", "rss").unwrap();
        assert!(!db.is_feed_circuit_open("https://bad.com/feed", "rss"));
    }

    /// RENAMED 2026-09-08: was `test_circuit_auto_resets_after_30_minutes`.
    /// The feed breaker's first tier is now 10 minutes (shared ladder), so 31
    /// minutes still half-opens — the assertion is unchanged, only the name
    /// stopped naming a constant that no longer exists.
    #[test]
    fn test_feed_circuit_auto_resets_once_the_cooldown_elapses() {
        let db = test_db();
        for _ in 0..5 {
            db.record_feed_failure("https://stale.com/feed", "rss", "timeout")
                .unwrap();
        }
        assert!(db.is_feed_circuit_open("https://stale.com/feed", "rss"));

        // Backdate circuit_opened_at to 31 minutes ago
        let conn = db.conn.lock();
        conn.execute(
            "UPDATE feed_health SET circuit_opened_at = datetime('now', '-31 minutes') WHERE feed_origin = ?1",
            rusqlite::params!["https://stale.com/feed"],
        )
        .unwrap();
        drop(conn);

        // Circuit should auto-reset (half-open)
        assert!(!db.is_feed_circuit_open("https://stale.com/feed", "rss"));

        // Verify health record was updated
        let health = db.get_feed_health("https://stale.com/feed", "rss").unwrap();
        assert!(!health.circuit_open);
        assert_eq!(health.consecutive_failures, 0);
    }

    /// UPDATED 2026-09-08: the per-feed breaker now shares the source
    /// breaker's escalating ladder, so its first tier is 10 minutes, not a
    /// hard 30 — the two constants previously disagreed with nothing
    /// explaining why. 9 minutes is the new "still inside the first tier".
    #[test]
    fn test_feed_circuit_stays_open_inside_the_first_tier() {
        let db = test_db();
        for _ in 0..5 {
            db.record_feed_failure("https://recent.com/feed", "rss", "timeout")
                .unwrap();
        }
        assert!(db.is_feed_circuit_open("https://recent.com/feed", "rss"));

        let conn = db.conn.lock();
        conn.execute(
            "UPDATE feed_health SET circuit_opened_at = datetime('now', '-9 minutes') WHERE feed_origin = ?1",
            rusqlite::params!["https://recent.com/feed"],
        )
        .unwrap();
        drop(conn);

        assert!(db.is_feed_circuit_open("https://recent.com/feed", "rss"));
    }

    /// The per-feed breaker escalates like the source breaker: a feed that
    /// never recovers is not re-tried on the same short cycle forever.
    #[test]
    fn feed_circuit_cooldown_escalates_without_a_success() {
        let db = test_db();
        let feed = "https://escalating.com/feed";

        let open_it = || {
            for _ in 0..5 {
                db.record_feed_failure(feed, "rss", "timeout").unwrap();
            }
        };
        let backdate = |minutes: i64| {
            db.conn
                .lock()
                .execute(
                    "UPDATE feed_health SET circuit_opened_at = datetime('now', ?2) WHERE feed_origin = ?1",
                    params![feed, format!("-{minutes} minutes")],
                )
                .unwrap();
        };

        open_it();
        backdate(11);
        assert!(
            !db.is_feed_circuit_open(feed, "rss"),
            "first tier is 10 minutes"
        );

        open_it();
        backdate(11);
        assert!(
            db.is_feed_circuit_open(feed, "rss"),
            "a reopen without a success must not release again at 11 minutes"
        );
        backdate(61);
        assert!(
            !db.is_feed_circuit_open(feed, "rss"),
            "second tier is 60 minutes"
        );

        // A success wipes the ladder — same rule as the source breaker.
        db.record_feed_success(feed, "rss").unwrap();
        open_it();
        backdate(11);
        assert!(
            !db.is_feed_circuit_open(feed, "rss"),
            "after a success the feed is back on the 10-minute tier"
        );
    }
}
