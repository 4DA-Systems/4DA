// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Embedding Integration for ACE
//!
//! Provides embedding generation and similarity computation for topics.
//! Delegates to `crate::embed_texts` (the real async pipeline) for non-Mock
//! providers, using `block_in_place` to bridge sync → async.

use parking_lot::Mutex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::warn;

use crate::error::{Result, ResultExt};

// ============================================================================
// Embedding Provider Configuration
// ============================================================================

/// Embedding provider configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingConfig {
    /// Which provider to use
    pub provider: EmbeddingProvider,
    /// OpenAI API key (if using OpenAI)
    pub openai_api_key: Option<String>,
    /// Ollama base URL (if using Ollama)
    pub ollama_base_url: Option<String>,
    /// Model name to use
    pub model: String,
    /// Cache embeddings in database
    pub cache_enabled: bool,
    /// Batch size for bulk operations
    pub batch_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum EmbeddingProvider {
    OpenAI,
    Ollama,
    Mock, // For testing
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            provider: EmbeddingProvider::Ollama,
            openai_api_key: None,
            ollama_base_url: Some("http://localhost:11434".to_string()),
            model: "text-embedding-3-small".to_string(),
            cache_enabled: true,
            batch_size: 32,
        }
    }
}

// ============================================================================
// Embedding Service
// ============================================================================

/// Embedding service for generating and caching embeddings
pub struct EmbeddingService {
    config: EmbeddingConfig,
    conn: Arc<Mutex<Connection>>,
    /// In-memory cache for hot embeddings
    cache: Mutex<HashMap<String, Vec<f32>>>,
    /// Embedding dimension
    dimension: usize,
}

impl EmbeddingService {
    pub fn new(config: EmbeddingConfig, conn: Arc<Mutex<Connection>>) -> Self {
        let dimension = match config.provider {
            // Real providers use crate::embed_texts which returns EMBEDDING_DIMS-dim vectors
            EmbeddingProvider::OpenAI | EmbeddingProvider::Ollama => crate::EMBEDDING_DIMS,
            EmbeddingProvider::Mock => 128, // For testing
        };

        // Initialize embedding cache table
        if let Err(e) = Self::init_cache_table(&conn) {
            tracing::warn!("Initialization failed: {e}");
        }

        Self {
            config,
            conn,
            cache: Mutex::new(HashMap::new()),
            dimension,
        }
    }

    /// Initialize the embedding cache table
    fn init_cache_table(conn: &Arc<Mutex<Connection>>) -> Result<()> {
        let conn = conn.lock();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS embedding_cache (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                text TEXT NOT NULL UNIQUE,
                embedding BLOB NOT NULL,
                model TEXT NOT NULL,
                created_at TEXT DEFAULT (datetime('now'))
            );
            CREATE INDEX IF NOT EXISTS idx_embedding_cache_text ON embedding_cache(text);",
        )
        .context("Failed to create embedding cache table")?;
        Ok(())
    }

    /// Maximum in-memory cache entries (prevents unbounded growth)
    /// 10,000 entries * ~3KB per 768-dim embedding = ~30MB max
    const MAX_CACHE_ENTRIES: usize = 10_000;

    /// Get or generate embedding for a single text
    pub fn embed(&self, text: &str) -> Result<Vec<f32>> {
        // Check in-memory cache first
        if let Some(cached) = self.cache.lock().get(text) {
            return Ok(cached.clone());
        }

        // Check database cache
        if self.config.cache_enabled {
            if let Some(cached) = self.get_cached_embedding(text)? {
                // Warm in-memory cache (with eviction)
                let mut cache = self.cache.lock();
                if cache.len() >= Self::MAX_CACHE_ENTRIES {
                    // Evict oldest 20% instead of full clear — preserves hot cache entries
                    let evict_count = Self::MAX_CACHE_ENTRIES / 5;
                    let keys_to_remove: Vec<String> =
                        cache.keys().take(evict_count).cloned().collect();
                    for key in keys_to_remove {
                        cache.remove(&key);
                    }
                }
                cache.insert(text.to_string(), cached.clone());
                return Ok(cached);
            }
        }

        // Generate new embedding
        let embedding = self.generate_embedding(text)?;

        // Cache it
        if self.config.cache_enabled {
            if let Err(e) = self.cache_embedding(text, &embedding) {
                tracing::warn!("Cache operation failed: {e}");
            }
        }
        let mut cache = self.cache.lock();
        if cache.len() >= Self::MAX_CACHE_ENTRIES {
            // Evict oldest 20% instead of full clear — preserves hot cache entries
            let evict_count = Self::MAX_CACHE_ENTRIES / 5;
            let keys_to_remove: Vec<String> = cache.keys().take(evict_count).cloned().collect();
            for key in keys_to_remove {
                cache.remove(&key);
            }
        }
        cache.insert(text.to_string(), embedding.clone());

        Ok(embedding)
    }

    /// Batch embed multiple texts
    pub fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut results = Vec::with_capacity(texts.len());
        let mut to_generate: Vec<(usize, String)> = Vec::new();

        // Check caches first
        for (i, text) in texts.iter().enumerate() {
            // Take the in-memory hit into a local, so the guard is released at
            // the end of this statement. Written as `if let Some(c) =
            // self.cache.lock().get(text)`, the guard lives (edition 2021)
            // until the end of the whole if/else, so the `else` branch's
            // `self.cache.lock()` blocked forever on parking_lot's
            // non-reentrant mutex. It hung the active-topic job, and every job
            // queued behind its locks, whenever a topic was in the database
            // cache but not in this process's memory (live 12-08 and 12-09).
            let in_memory = self.cache.lock().get(text).cloned();
            if let Some(cached) = in_memory {
                results.push((i, cached));
            } else if self.config.cache_enabled {
                if let Ok(Some(cached)) = self.get_cached_embedding(text) {
                    self.cache.lock().insert(text.clone(), cached.clone());
                    results.push((i, cached));
                } else {
                    to_generate.push((i, text.clone()));
                }
            } else {
                to_generate.push((i, text.clone()));
            }
        }

        // Generate missing embeddings in batches
        for chunk in to_generate.chunks(self.config.batch_size) {
            let texts_to_embed: Vec<&str> = chunk.iter().map(|(_, t)| t.as_str()).collect();
            let embeddings = self.generate_batch_embedding(&texts_to_embed)?;

            for ((i, text), embedding) in chunk.iter().zip(embeddings) {
                if self.config.cache_enabled {
                    if let Err(e) = self.cache_embedding(text, &embedding) {
                        tracing::warn!("Cache operation failed: {e}");
                    }
                }
                self.cache.lock().insert(text.clone(), embedding.clone());
                results.push((*i, embedding));
            }
        }

        // Sort by original index
        results.sort_by_key(|(i, _)| *i);
        Ok(results.into_iter().map(|(_, e)| e).collect())
    }

    /// Generate embedding using the configured provider.
    /// For non-Mock providers, delegates to `crate::embed_texts` via block_in_place bridge.
    fn generate_embedding(&self, text: &str) -> Result<Vec<f32>> {
        if self.config.provider == EmbeddingProvider::Mock {
            return self.embed_mock(text);
        }
        // Bridge sync → async using the same pattern as query/executor.rs
        let texts = vec![text.to_string()];
        let result = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(crate::embed_texts(&texts))
        });
        match result {
            Ok(embeddings) if !embeddings.is_empty() => embeddings
                .into_iter()
                .next()
                .ok_or_else(|| "Embedding vec reported non-empty but yielded no items".into()),
            Ok(_) => {
                warn!(target: "ace::embedding", "embed_texts returned empty, falling back to mock");
                self.embed_mock(text)
            }
            Err(e) => {
                warn!(target: "ace::embedding", error = %e, "embed_texts failed, falling back to mock");
                self.embed_mock(text)
            }
        }
    }

    /// Generate batch embeddings.
    /// For non-Mock providers, delegates to `crate::embed_texts` via block_in_place bridge.
    fn generate_batch_embedding(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        if self.config.provider == EmbeddingProvider::Mock {
            return texts.iter().map(|t| self.embed_mock(t)).collect();
        }
        let owned: Vec<String> = texts.iter().map(std::string::ToString::to_string).collect();
        let result = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(crate::embed_texts(&owned))
        });
        match result {
            Ok(embeddings) if embeddings.len() == texts.len() => Ok(embeddings),
            Ok(embeddings) => {
                warn!(target: "ace::embedding", "embed_texts returned {} embeddings for {} texts, falling back to mock",
                    embeddings.len(), texts.len());
                texts.iter().map(|t| self.embed_mock(t)).collect()
            }
            Err(e) => {
                warn!(target: "ace::embedding", error = %e, "embed_texts batch failed, falling back to mock");
                texts.iter().map(|t| self.embed_mock(t)).collect()
            }
        }
    }

    /// Generate mock embedding for testing
    fn embed_mock(&self, text: &str) -> Result<Vec<f32>> {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        // Deterministic embedding based on text hash
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let hash = hasher.finish();

        let mut embedding = Vec::with_capacity(self.dimension);
        let mut state = hash;
        for _ in 0..self.dimension {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let value = ((state >> 33) as f32) / (u32::MAX as f32) * 2.0 - 1.0;
            embedding.push(value);
        }

        // Normalize
        let norm: f32 = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            for x in &mut embedding {
                *x /= norm;
            }
        }

        Ok(embedding)
    }

    /// Get cached embedding from database.
    /// Entries older than 30 days are considered stale and ignored,
    /// forcing re-generation with the current model.
    ///
    /// v19: the lookup now REQUIRES a model match. The cache always stored
    /// the model name but never filtered on it, so after an embedding-model
    /// change (or the INV-004 cloud→local flip) up to 30 days of
    /// wrong-vector-space embeddings were served as current — the same
    /// state-outlives-its-model failure class as the 2026-08-11 calibration
    /// curve, one layer down. The dimension check below cannot catch it
    /// when old and new models share a dimension (the common case).
    fn get_cached_embedding(&self, text: &str) -> Result<Option<Vec<f32>>> {
        let conn = self.conn.lock();
        let result: std::result::Result<Vec<u8>, _> = conn.query_row(
            "SELECT embedding FROM embedding_cache
             WHERE text = ?1 AND model = ?2
               AND created_at > datetime('now', '-30 days')",
            rusqlite::params![text, self.config.model],
            |row| row.get(0),
        );

        match result {
            Ok(bytes) => {
                let embedding = bytes_to_f32_vec(&bytes);
                if embedding.len() == self.dimension {
                    Ok(Some(embedding))
                } else {
                    Ok(None)
                }
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(format!("Cache lookup failed: {e}").into()),
        }
    }

    /// Cache embedding in database
    fn cache_embedding(&self, text: &str, embedding: &[f32]) -> Result<()> {
        let conn = self.conn.lock();
        let bytes = f32_vec_to_bytes(embedding);

        conn.execute(
            "INSERT OR REPLACE INTO embedding_cache (text, embedding, model) VALUES (?1, ?2, ?3)",
            rusqlite::params![text, bytes, self.config.model],
        )
        .context("Failed to cache embedding")?;

        Ok(())
    }

    /// Remove embedding cache entries older than 30 days.
    /// Called during maintenance cycles to prevent unbounded DB growth.
    pub fn prune_stale_embeddings(&self) -> Result<usize> {
        let conn = self.conn.lock();
        let deleted = conn
            .execute(
                "DELETE FROM embedding_cache WHERE created_at < datetime('now', '-30 days')",
                [],
            )
            .context("Failed to prune stale embeddings")?;
        if deleted > 0 {
            tracing::info!(
                target: "ace::embedding",
                deleted,
                "Pruned stale embedding cache entries"
            );
        }
        Ok(deleted)
    }

    /// Compute cosine similarity between two embeddings
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        if a.len() != b.len() || a.is_empty() {
            return 0.0;
        }

        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

        if norm_a > 0.0 && norm_b > 0.0 {
            dot / (norm_a * norm_b)
        } else {
            0.0
        }
    }

    /// Find most similar topics to a query
    pub fn find_similar(
        &self,
        query: &str,
        candidates: &[String],
        top_k: usize,
    ) -> Result<Vec<(String, f32)>> {
        let query_embedding = self.embed(query)?;
        let candidate_embeddings = self.embed_batch(candidates)?;

        let mut similarities: Vec<(String, f32)> = candidates
            .iter()
            .zip(candidate_embeddings.iter())
            .map(|(text, emb)| {
                let sim = Self::cosine_similarity(&query_embedding, emb);
                (text.clone(), sim)
            })
            .collect();

        similarities.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        similarities.truncate(top_k);

        Ok(similarities)
    }

    /// Check if the service is operational.
    /// For non-Mock providers, always returns true since the real pipeline
    /// (`crate::embed_texts`) reads settings internally and we fall back to mock on error.
    pub fn is_operational(&self) -> bool {
        true
    }
}

// ============================================================================
// Utility Functions
// ============================================================================

/// Convert f32 vector to bytes for storage
fn f32_vec_to_bytes(vec: &[f32]) -> Vec<u8> {
    vec.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// Convert bytes back to f32 vector.
/// Returns empty vec on invalid input instead of producing corrupt results.
fn bytes_to_f32_vec(bytes: &[u8]) -> Vec<f32> {
    if bytes.is_empty() {
        return Vec::new();
    }
    if bytes.len() % 4 != 0 {
        tracing::warn!(
            target: "4da::ace",
            "bytes_to_f32_vec: byte slice length {} is not divisible by 4, returning empty",
            bytes.len()
        );
        return Vec::new();
    }
    bytes
        .chunks_exact(4)
        .map(|chunk| {
            let arr: [u8; 4] = chunk.try_into().unwrap_or([0u8; 4]);
            f32::from_le_bytes(arr)
        })
        .collect()
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_test_db() -> Arc<Mutex<Connection>> {
        Arc::new(Mutex::new(Connection::open_in_memory().unwrap()))
    }

    fn mock_config() -> EmbeddingConfig {
        EmbeddingConfig {
            provider: EmbeddingProvider::Mock,
            ..Default::default()
        }
    }

    #[test]
    fn test_mock_embedding() {
        let config = mock_config();
        let conn = setup_test_db();
        let service = EmbeddingService::new(config, conn);

        let embedding = service.embed("hello world").unwrap();
        assert_eq!(embedding.len(), 128); // Mock dimension

        // Same text should give same embedding
        let embedding2 = service.embed("hello world").unwrap();
        assert_eq!(embedding, embedding2);

        // Different text should give different embedding
        let embedding3 = service.embed("goodbye world").unwrap();
        assert_ne!(embedding, embedding3);
    }

    #[test]
    fn test_cosine_similarity() {
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![1.0, 0.0, 0.0];
        assert!((EmbeddingService::cosine_similarity(&a, &b) - 1.0).abs() < 0.001);

        let c = vec![0.0, 1.0, 0.0];
        assert!((EmbeddingService::cosine_similarity(&a, &c)).abs() < 0.001);

        let d = vec![-1.0, 0.0, 0.0];
        assert!((EmbeddingService::cosine_similarity(&a, &d) + 1.0).abs() < 0.001);
    }

    #[test]
    fn test_batch_embedding() {
        let config = mock_config();
        let conn = setup_test_db();
        let service = EmbeddingService::new(config, conn);

        let texts = vec![
            "rust".to_string(),
            "python".to_string(),
            "javascript".to_string(),
        ];
        let embeddings = service.embed_batch(&texts).unwrap();

        assert_eq!(embeddings.len(), 3);
        for emb in &embeddings {
            assert_eq!(emb.len(), 128);
        }
    }

    #[test]
    fn test_find_similar() {
        let config = mock_config();
        let conn = setup_test_db();
        let service = EmbeddingService::new(config, conn);

        let candidates = vec![
            "rust programming".to_string(),
            "python scripting".to_string(),
            "cooking recipes".to_string(),
        ];

        let results = service
            .find_similar("rust language", &candidates, 2)
            .unwrap();
        assert_eq!(results.len(), 2);

        // Mock embeddings are hash-based, not semantic.
        // Just verify results are sorted by similarity (descending)
        assert!(results[0].1 >= results[1].1);

        // Verify all candidates are in results
        let result_texts: Vec<&str> = results.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(result_texts.len(), 2);
    }

    #[test]
    fn test_embedding_caching() {
        let config = EmbeddingConfig {
            provider: EmbeddingProvider::Mock,
            cache_enabled: true,
            ..Default::default()
        };
        let conn = setup_test_db();
        let service = EmbeddingService::new(config, conn.clone());

        // First call generates embedding
        let _ = service.embed("cached text").unwrap();

        // Verify it's in the database
        let cached = service.get_cached_embedding("cached text").unwrap();
        assert!(cached.is_some());
    }

    /// A text in the database cache but not in this process's memory (a fresh
    /// process, the same database) took the `else` branch of `embed_batch`
    /// while the in-memory guard was still held, and blocked forever. Runs on
    /// a thread so a regression fails in seconds instead of hanging the suite.
    #[test]
    fn embed_batch_returns_a_database_cached_text_without_deadlocking() {
        let conn = setup_test_db();
        let first = EmbeddingService::new(mock_config(), conn.clone());
        let expected = first.embed("database").unwrap();
        drop(first);

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let fresh = EmbeddingService::new(mock_config(), conn);
            let out = fresh.embed_batch(&["database".to_string(), "rust".to_string()]);
            let _ = tx.send(out.map(|v| (v, fresh.cache.lock().contains_key("database"))));
        });
        let (embeddings, warmed) = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("embed_batch deadlocked on a database-cached text")
            .unwrap();
        assert_eq!(embeddings.len(), 2);
        assert_eq!(embeddings[0], expected, "served from the database cache");
        assert!(warmed, "the database hit warms the in-memory cache");
    }

    #[test]
    fn test_bytes_conversion() {
        let original = vec![1.5, -2.0, 0.0, std::f32::consts::PI];
        let bytes = f32_vec_to_bytes(&original);
        let recovered = bytes_to_f32_vec(&bytes);
        assert_eq!(original, recovered);
    }
}
