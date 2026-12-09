// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Dependency-table self-heal purges and filesystem reconciles.
//!
//! Write-time guards (`queries::is_excluded_project_path`, the ACE scanner
//! skip lists) stop NEW pollution; the functions here heal EXISTING installs
//! whose tables were written before a guard existed, plus drift no write
//! guard can catch (projects deleted/moved on disk). All are idempotent,
//! transactional, and called from startup cleanup (`app_setup`) or the
//! post-scan reconcile (`ace_commands::scanning`):
//!
//! - [`purge_agent_infra_dependencies`] — tier-1 `.claude`/`.codex` rows +
//!   duplicate-identity collapse (#212 precedent);
//! - [`purge_non_project_intelligence`] — full canonical inclusion policy
//!   (tiers 1+2) across every path-keyed intelligence table (Wave 6);
//! - [`purge_builtin_import_dependencies`] — import-scraped Node/Python
//!   builtin modules + the stale decision windows they minted (Wave 8a);
//! - [`prune_orphaned_project_dependencies`] — rows of projects that no
//!   longer exist on disk, or whose directory no longer holds a manifest
//!   (Wave 8a; manifest-less shells and the instance tables, 2026-10-01).

use rusqlite::{params, Result as SqliteResult};

use crate::db::table_exists;

/// Counts from a [`purge_agent_infra_dependencies`] self-heal pass.
#[derive(Debug, Default, Clone, Copy)]
pub struct AgentInfraPurge {
    /// `.claude`/`.codex`/temp rows deleted from `user_dependencies`.
    pub user_dependencies: usize,
    /// `.claude`/`.codex`/temp rows deleted from `dependency_snapshots`.
    pub dependency_snapshots: usize,
    /// Duplicate-identity rows collapsed (slash-style/case path variants).
    pub duplicates: usize,
    /// Residual rows whose `project_path` was rewritten to the canonical form.
    pub canonicalized: usize,
}

impl AgentInfraPurge {
    pub fn total(&self) -> usize {
        self.user_dependencies + self.dependency_snapshots + self.duplicates
    }
}

/// Rows the dependency walks can no longer reach: everything under a project
/// the user EXCLUDED from their stack, plus alerts whose package no remaining
/// dependency row names.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExcludedPurge {
    pub user_dependencies: usize,
    pub project_dependencies: usize,
    pub alerts: usize,
    /// Rows deleted from the installed inventory (`dependency_instances`,
    /// `dependency_edges`) and `dependency_snapshots`.
    pub inventory: usize,
}

impl ExcludedPurge {
    pub fn total(&self) -> usize {
        self.user_dependencies + self.project_dependencies + self.alerts + self.inventory
    }
}

/// A transaction that takes the write lock when it begins. The purges below
/// read before they write. In a deferred transaction the first write has to
/// upgrade a read snapshot, and SQLite refuses that upgrade with SQLITE_BUSY
/// at once, without the busy handler, when another connection holds the write
/// lock or has committed since the read began. Startup lost the
/// excluded-project purge that way at 3 of 4 GUI start-ups on 2026-12-08/09
/// ("database is locked" 58 ms after it began). Taking the lock up front waits
/// on busy_timeout like any other writer.
fn write_tx(conn: &rusqlite::Connection) -> SqliteResult<rusqlite::Transaction<'_>> {
    rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
}

/// Retire the rows of projects the user has EXCLUDED from their stack.
///
/// The lockfile and manifest walks skip excluded paths, so nothing ever
/// revisits their rows: on the live box (2026-09-05) the 1,846
/// `user_dependencies` rows of an excluded foreign clone — and the 109 rkyv
/// alerts derived from them — outlived the exclusion by a day. Every reader
/// filters excluded paths, but a row no reader may use and no walk will prune
/// still counts in "Your stack" totals and still feeds the audit denominator.
///
/// Alerts go in two passes: those stamped with an excluded `project_path`, then
/// those whose package (case-insensitive) is named by NO remaining dependency
/// row anywhere — an alert with no dependency behind it cannot affect the user.
/// Alerts for packages still present somewhere are kept for the next scoped
/// audit to re-evaluate. Same startup-cleanup precedent as the agent-infra
/// purge below; the caller passes `project_inclusion::user_excluded_paths()`.
pub fn purge_excluded_project_rows(
    conn: &rusqlite::Connection,
    excluded: &[String],
) -> SqliteResult<ExcludedPurge> {
    let mut out = ExcludedPurge::default();
    if excluded.is_empty() {
        return Ok(out);
    }
    let tx = write_tx(conn)?;
    // The inventory tables were missing here, so an excluded project's
    // `dependency_instances` / `dependency_edges` outlived the exclusion
    // forever (live 2026-10-02: 5,081 instances and 7,219 edges under seven
    // excluded project paths, last written 09-04 and 09-24). The readers scope
    // instances to included projects, but the rows still weighed on every
    // full-table read and the upgrade plan's inventory hash.
    for table in [
        "user_dependencies",
        "project_dependencies",
        "dependency_alerts",
        "dependency_instances",
        "dependency_edges",
        "dependency_snapshots",
    ] {
        if !table_exists(&tx, table) {
            continue;
        }
        let paths: Vec<String> = {
            let mut stmt = tx.prepare(&format!(
                "SELECT DISTINCT project_path FROM {table} WHERE project_path IS NOT NULL"
            ))?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.filter_map(Result::ok)
                .filter(|p| crate::project_inclusion::is_user_excluded(p, excluded))
                .collect()
        };
        for path in paths {
            let n = tx.execute(
                &format!("DELETE FROM {table} WHERE project_path = ?1"),
                params![path],
            )?;
            match table {
                "user_dependencies" => out.user_dependencies += n,
                "project_dependencies" => out.project_dependencies += n,
                "dependency_alerts" => out.alerts += n,
                _ => out.inventory += n,
            }
        }
    }
    out.alerts += tx.execute(
        "DELETE FROM dependency_alerts
         WHERE LOWER(package_name) NOT IN (SELECT LOWER(package_name) FROM user_dependencies)
           AND LOWER(package_name) NOT IN (SELECT LOWER(package_name) FROM project_dependencies)",
        [],
    )?;
    tx.commit()?;
    Ok(out)
}

/// Self-heal purge for dependency tables polluted by agent infrastructure.
///
/// Mirrors the `project_dependencies` startup purge precedent (app_setup):
/// existing installs carry rows scanned before the write-time exclusion
/// existed, so deleting at startup heals the live DB without manual surgery.
///
/// Three passes (single transaction — a startup crash mid-purge must not
/// leave a half-deduped table):
/// 1. Delete `.claude/` + `.codex/` rows from `user_dependencies` and
///    `dependency_snapshots` (SQLite `LIKE` is ASCII case-insensitive, so the
///    two slash-style patterns cover all four case/slash variants). The old
///    `%worktrees%agent-%` pattern was DROPPED: as a substring match it
///    deleted legitimate projects (`/home/u/worktrees/reagent-app`,
///    `D:\worktrees\agent-ui`) every startup while scans re-added them
///    (flip-flop churn) — and agent worktrees always live under
///    `.claude/worktrees/`, already covered by the segment patterns.
/// 2. Collapse duplicate identities: migration 67 canonicalized
///    `project_dependencies` paths (lowercase, forward slashes) but never
///    backfilled `user_dependencies`, so when write-time canonicalization
///    landed, every re-scanned project gained a second row set
///    (`D:\4DA\...` from before, `d:/4da/...` after). The group key MUST
///    mirror `canonicalize_project_path`: lowercasing is Windows-only — on
///    Linux `/home/u/App` and `/home/u/app` are genuinely distinct projects
///    and must NOT collapse. The hyphen->underscore package-name fold is only
///    valid for ecosystems that treat them as equivalent (crates.io, PyPI);
///    npm's `left-pad` and `left_pad` are DIFFERENT packages, so the fold is
///    restricted to rust/python ecosystem labels.
/// 3. Rewrite residual non-canonical paths to the canonical form (matches
///    `canonicalize_project_path`; lowercasing is Windows-only). Safe after
///    pass 2: each normalized identity now has exactly one row, so the
///    UNIQUE(project_path, package_name, ecosystem) key cannot collide.
pub fn purge_agent_infra_dependencies(
    conn: &rusqlite::Connection,
) -> SqliteResult<AgentInfraPurge> {
    const INFRA_PREDICATE: &str = "project_path LIKE '%/.claude/%' \
         OR project_path LIKE '%\\.claude\\%' \
         OR project_path LIKE '%/.codex/%' \
         OR project_path LIKE '%\\.codex\\%'";

    let tx = conn.unchecked_transaction()?;

    let user_dependencies = tx.execute(
        &format!("DELETE FROM user_dependencies WHERE {INFRA_PREDICATE}"),
        [],
    )?;
    let dependency_snapshots = tx.execute(
        &format!("DELETE FROM dependency_snapshots WHERE {INFRA_PREDICATE}"),
        [],
    )?;

    // Collapse slash-style (and on Windows, case) duplicates, keeping the
    // most recent row. Group key mirrors canonicalize_project_path exactly.
    let path_key = if cfg!(windows) {
        "LOWER(REPLACE(project_path, '\\', '/'))"
    } else {
        "REPLACE(project_path, '\\', '/')"
    };
    // Hyphen/underscore are interchangeable on crates.io and PyPI only.
    const NAME_KEY: &str = "CASE WHEN LOWER(ecosystem) IN \
            ('rust', 'cargo', 'crates.io', 'python', 'pypi', 'pip') \
         THEN LOWER(REPLACE(package_name, '-', '_')) \
         ELSE LOWER(package_name) END";
    let duplicates = tx.execute(
        &format!(
            "DELETE FROM user_dependencies WHERE rowid NOT IN (
                SELECT MAX(rowid) FROM user_dependencies
                GROUP BY {NAME_KEY}, {path_key}, LOWER(ecosystem)
            )"
        ),
        [],
    )?;

    // Rewrite survivors onto the canonical key so path-scoped readers (which
    // canonicalize their query path) can see them again.
    let canonicalized = tx.execute(
        &format!(
            "UPDATE user_dependencies SET project_path = {path_key}
             WHERE project_path <> {path_key}"
        ),
        [],
    )?;

    tx.commit()?;

    Ok(AgentInfraPurge {
        user_dependencies,
        dependency_snapshots,
        duplicates,
        canonicalized,
    })
}

/// Counts from a [`purge_non_project_intelligence`] self-heal pass.
#[derive(Debug, Default, Clone, Copy)]
pub struct NonProjectPurge {
    /// Hard-excluded rows deleted from `detected_projects`.
    pub detected_projects: usize,
    /// Hard-excluded rows deleted from `project_dependencies`.
    pub project_dependencies: usize,
    /// Hard-excluded rows deleted from `user_dependencies` (tier-2 sweep; the
    /// tier-1 SQL pass in [`purge_agent_infra_dependencies`] runs first).
    pub user_dependencies: usize,
    /// Hard-excluded rows deleted from `dependency_snapshots`.
    pub dependency_snapshots: usize,
    /// `detected_tech` rows deleted because EVERY evidence entry referenced a
    /// hard-excluded path.
    pub detected_tech_deleted: usize,
    /// `detected_tech` rows whose evidence was rewritten to drop entries
    /// referencing hard-excluded paths (real-project evidence kept).
    pub detected_tech_rewritten: usize,
}

impl NonProjectPurge {
    pub fn total(&self) -> usize {
        self.detected_projects
            + self.project_dependencies
            + self.user_dependencies
            + self.dependency_snapshots
            + self.detected_tech_deleted
    }
}

/// Delete all rows of `table` whose `path_col` is hard-excluded (tiers 1+2 of
/// the canonical project-inclusion policy). Predicate evaluated in Rust so the
/// SQL can never drift from `project_inclusion` — the June 2026 pollution fix
/// purged `project_dependencies` but missed `detected_projects` precisely
/// because each purge hand-rolled its own SQL patterns.
fn purge_hard_excluded_rows(
    conn: &rusqlite::Connection,
    table: &str,
    path_col: &str,
) -> SqliteResult<usize> {
    if !table_exists(conn, table) {
        return Ok(0);
    }
    let paths: Vec<String> = conn
        .prepare(&format!("SELECT DISTINCT {path_col} FROM {table}"))?
        .query_map([], |row| row.get::<_, String>(0))?
        .filter_map(std::result::Result::ok)
        .collect();
    let mut deleted = 0usize;
    for path in paths
        .iter()
        .filter(|p| crate::project_inclusion::is_hard_excluded(p))
    {
        deleted += conn.execute(
            &format!("DELETE FROM {table} WHERE {path_col} = ?1"),
            params![path],
        )?;
    }
    Ok(deleted)
}

/// Self-heal purge for EVERY intelligence table that keys rows by project
/// path, against the canonical hard-exclusion policy (tiers 1+2:
/// agent infra / temp + non-project scaffolding; strict-manifest mode waives
/// tier 2 so the receipts ledger's fixture stacks survive in ledger data
/// dirs). Extends the #212 precedent to `detected_projects` — which the June
/// 2026 pollution fix never covered, leaving five `.claude/plans/
/// ledger-fixtures/*` rows surfacing in the "Your Stack" list — plus
/// `project_dependencies`, the tier-2 sweep of `user_dependencies` /
/// `dependency_snapshots`, and `detected_tech` evidence hygiene. Idempotent;
/// single transaction.
pub fn purge_non_project_intelligence(
    conn: &rusqlite::Connection,
) -> SqliteResult<NonProjectPurge> {
    let tx = write_tx(conn)?;
    let mut counts = NonProjectPurge {
        detected_projects: purge_hard_excluded_rows(&tx, "detected_projects", "path")?,
        project_dependencies: purge_hard_excluded_rows(
            &tx,
            "project_dependencies",
            "project_path",
        )?,
        user_dependencies: purge_hard_excluded_rows(&tx, "user_dependencies", "project_path")?,
        dependency_snapshots: purge_hard_excluded_rows(
            &tx,
            "dependency_snapshots",
            "project_path",
        )?,
        ..Default::default()
    };

    // detected_tech accumulates manifest-path evidence strings ("Found in
    // <path>"; "; "-joined). Drop entries that reference hard-excluded paths;
    // delete the row outright when nothing legitimate remains (its tech was
    // only ever evidenced by scaffolding).
    if table_exists(&tx, "detected_tech") {
        let rows: Vec<(i64, String)> = tx
            .prepare("SELECT id, evidence FROM detected_tech WHERE evidence IS NOT NULL")?
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .filter_map(std::result::Result::ok)
            .collect();
        for (id, evidence) in rows {
            let parts: Vec<&str> = evidence.split("; ").collect();
            let kept: Vec<&str> = parts
                .iter()
                .filter(|e| !crate::project_inclusion::is_hard_excluded(e))
                .copied()
                .collect();
            if kept.len() == parts.len() {
                continue;
            }
            if kept.is_empty() {
                tx.execute("DELETE FROM detected_tech WHERE id = ?1", params![id])?;
                counts.detected_tech_deleted += 1;
            } else {
                tx.execute(
                    "UPDATE detected_tech SET evidence = ?1 WHERE id = ?2",
                    params![kept.join("; "), id],
                )?;
                counts.detected_tech_rewritten += 1;
            }
        }
    }

    tx.commit()?;
    Ok(counts)
}

/// Counts from a [`purge_builtin_import_dependencies`] self-heal pass.
#[derive(Debug, Default, Clone, Copy)]
pub struct BuiltinImportPurge {
    /// Builtin-module rows deleted from `user_dependencies`.
    pub user_dependencies: usize,
    /// Builtin-module rows deleted from `project_dependencies`.
    pub project_dependencies: usize,
    /// Builtin-module rows deleted from `dependency_snapshots`.
    pub dependency_snapshots: usize,
    /// Open decision windows closed because their dependency was a builtin
    /// with no surviving dependency row of the same name.
    pub windows_closed: usize,
}

impl BuiltinImportPurge {
    pub fn total(&self) -> usize {
        self.user_dependencies + self.project_dependencies + self.dependency_snapshots
    }
}

/// True when `column` exists on `table` (which must exist).
fn column_exists(conn: &rusqlite::Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1"),
        params![column],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

/// The ecosystem labels whose PROVENANCE-KEYED builtin purge arm applies
/// (js/py builtin registries are name-based and unambiguous). Rust rows are
/// NEVER candidates — `http`/`url` in `ecosystem='rust'` are real crates.
const IMPORT_SCRAPE_PURGE_ECOSYSTEMS: &str =
    "('javascript', 'js', 'npm', 'node', 'python', 'py', 'pypi', 'pip')";

/// Ecosystems the LEGACY (provenance-unknown) heuristic arm sweeps: js/py
/// plus go — pre-fix go import scrape stored stdlib packages by last path
/// segment ("http" from net/http, "json" from encoding/json).
const LEGACY_PURGE_ECOSYSTEMS: &str =
    "('javascript', 'js', 'npm', 'node', 'python', 'py', 'pypi', 'pip', 'go', 'golang')";

/// Legacy-arm builtin predicate: js/py via the canonical registries; go via
/// the curated stdlib last-segment list (full go module paths never match).
fn is_legacy_builtin_row(ecosystem: &str, name: &str) -> bool {
    match ecosystem.to_lowercase().as_str() {
        "go" | "golang" => crate::ace::builtin_modules::is_go_stdlib_name(&name.to_lowercase()),
        _ => crate::ace::builtin_modules::is_builtin_for_ecosystem(ecosystem, name),
    }
}

/// Delete builtin-module rows from one dependency table. Two arms:
///
/// **Arm A — provenance-keyed** (`detected_from = 'import_scrape'`): the
/// scanner itself labeled the row as inferred from source import lines, so a
/// builtin name here is pollution by definition, versioned or not. Rows
/// labeled 'manifest' are IMMUNE — a user CAN declare the npm `buffer`
/// polyfill in package.json, and its row may legitimately carry
/// `version = NULL` (no lockfile). js/py ecosystems only: post-fix go scrape
/// filters stdlib by full import path before persisting, so surviving go
/// 'import_scrape' rows are legitimate modules.
///
/// **Arm B — legacy heuristic** (`detected_from = 'unknown'`, i.e. rows
/// written before migration 87; also every `dependency_snapshots` row — that
/// table has no provenance column): builtin name + `version IS NULL` +
/// `is_direct = 1`, over js/py/go. One-shot best-effort by design: a
/// manifest-declared builtin-shadow row that predates provenance is purged
/// ONCE here, then re-added by the next scan with provenance='manifest' and
/// permanently immune — churn happens at most once, then stable.
///
/// What both arms deliberately KEEP:
/// - versioned legacy rows: npm polyfills (`buffer@5.7.1`, `events@3.3.0`,
///   `string_decoder@1.3.0`) come from lockfiles WITH versions;
/// - `is_direct = 0` legacy rows: lockfile transitives, even unversioned;
/// - every rust row: the `http`/`url`/`base64` CRATES survive;
/// - full-path go module rows (`github.com/...` always contains a dot).
fn purge_builtin_rows(
    conn: &rusqlite::Connection,
    table: &str,
    ecosystem_col: &str,
) -> SqliteResult<usize> {
    if !table_exists(conn, table) {
        return Ok(0);
    }
    let has_provenance = column_exists(conn, table, "detected_from");
    let mut deleted = 0usize;

    let mut delete_matching =
        |sql: String, predicate: &dyn Fn(&str, &str) -> bool| -> SqliteResult<()> {
            let rows: Vec<(i64, String, String)> = conn
                .prepare(&sql)?
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .filter_map(std::result::Result::ok)
                .collect();
            for (rowid, name, ecosystem) in rows {
                if predicate(&ecosystem, &name) {
                    deleted += conn.execute(
                        &format!("DELETE FROM {table} WHERE rowid = ?1"),
                        params![rowid],
                    )?;
                }
            }
            Ok(())
        };

    // Arm A: provenance-keyed.
    if has_provenance {
        delete_matching(
            format!(
                "SELECT rowid, package_name, {ecosystem_col} FROM {table}
                 WHERE detected_from = 'import_scrape'
                   AND LOWER({ecosystem_col}) IN {IMPORT_SCRAPE_PURGE_ECOSYSTEMS}"
            ),
            &crate::ace::builtin_modules::is_builtin_for_ecosystem,
        )?;
    }

    // Arm B: legacy heuristic, restricted to provenance-unknown rows when the
    // column exists (tables without it are all-legacy by definition).
    let legacy_filter = if has_provenance {
        "AND detected_from = 'unknown'"
    } else {
        ""
    };
    delete_matching(
        format!(
            "SELECT rowid, package_name, {ecosystem_col} FROM {table}
             WHERE version IS NULL AND is_direct = 1 {legacy_filter}
               AND LOWER({ecosystem_col}) IN {LEGACY_PURGE_ECOSYSTEMS}"
        ),
        &is_legacy_builtin_row,
    )?;

    Ok(deleted)
}

/// Self-heal purge for import-scraped BUILTIN modules persisted as user
/// dependencies (Node builtins `fs`/`path`/`http`/..., Python stdlib
/// `os`/`json`/..., go stdlib last segments). The scanner no longer persists
/// these (see `ace::builtin_modules`) and now labels every row's provenance
/// (`detected_from`), but existing installs carry rows written before the
/// fix — one of which ("http" from an import scrape) minted a phantom
/// "Security: http" decision window. Sweeps `user_dependencies`,
/// `project_dependencies` (which would otherwise re-seed `user_dependencies`
/// on the next sync), and `dependency_snapshots` (see [`purge_builtin_rows`]
/// for the two-arm provenance/legacy semantics); then closes open decision
/// windows whose `dependency` is a builtin name with NO surviving
/// `user_dependencies` row of the same name — any surviving row protects the
/// window, versioned or not (the rust `url` crate can legitimately sit at
/// `version = NULL` after a manifest-only scan, and its window must not be
/// invalidated). Idempotent; single transaction. Mirrors the #212/#214
/// startup self-heal precedent.
pub fn purge_builtin_import_dependencies(
    conn: &rusqlite::Connection,
) -> SqliteResult<BuiltinImportPurge> {
    let tx = write_tx(conn)?;
    let mut counts = BuiltinImportPurge {
        user_dependencies: purge_builtin_rows(&tx, "user_dependencies", "ecosystem")?,
        project_dependencies: purge_builtin_rows(&tx, "project_dependencies", "language")?,
        dependency_snapshots: purge_builtin_rows(&tx, "dependency_snapshots", "ecosystem")?,
        ..Default::default()
    };

    // Close the stale windows this pollution class minted. Predicated on the
    // builtin REGISTRY (not on what this run deleted) so a window that
    // outlived an earlier partial cleanup is still healed.
    if table_exists(&tx, "decision_windows") && table_exists(&tx, "user_dependencies") {
        let open: Vec<(i64, String)> = tx
            .prepare(
                "SELECT id, dependency FROM decision_windows
                 WHERE status = 'open' AND dependency IS NOT NULL AND dependency <> ''",
            )?
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .filter_map(std::result::Result::ok)
            .collect();
        for (id, dep) in open {
            let name = dep.to_lowercase();
            let is_builtin = crate::ace::builtin_modules::is_node_builtin(&name)
                || crate::ace::builtin_modules::is_python_stdlib(&name)
                || crate::ace::builtin_modules::is_go_stdlib_name(&name);
            if !is_builtin {
                continue;
            }
            // Survivor = ANY same-name dependency row still present after
            // this purge's deletions, regardless of version or ecosystem.
            // The purge keeps real-but-unversioned rows (e.g. the rust
            // http/url crates from a manifest-only scan), and a window
            // backed by a row the purge KEPT must never be invalidated.
            let survivors: i64 = tx.query_row(
                "SELECT COUNT(*) FROM user_dependencies
                 WHERE LOWER(package_name) = ?1",
                params![name],
                |row| row.get(0),
            )?;
            if survivors == 0 {
                counts.windows_closed += tx.execute(
                    "UPDATE decision_windows
                     SET status = 'closed', closed_at = datetime('now'),
                         outcome = 'invalidated'
                     WHERE id = ?1 AND status = 'open'",
                    params![id],
                )?;
            }
        }
    }

    tx.commit()?;
    Ok(counts)
}

/// Counts from a [`prune_orphaned_project_dependencies`] reconcile pass.
#[derive(Debug, Default, Clone, Copy)]
pub struct OrphanedProjectPurge {
    /// Distinct project paths found missing on disk.
    pub orphaned_paths: usize,
    /// Rows deleted from `user_dependencies`.
    pub user_dependencies: usize,
    /// Rows deleted from `project_dependencies`.
    pub project_dependencies: usize,
    /// Rows deleted from `dependency_snapshots`.
    pub dependency_snapshots: usize,
    /// Rows deleted from `dependency_instances` (multi-version inventory).
    pub dependency_instances: usize,
    /// Rows deleted from `dependency_edges` (the inventory's graph).
    pub dependency_edges: usize,
}

impl OrphanedProjectPurge {
    pub fn total(&self) -> usize {
        self.user_dependencies
            + self.project_dependencies
            + self.dependency_snapshots
            + self.dependency_instances
            + self.dependency_edges
    }
}

/// Production "is this project gone?" probe for the orphan reconcile.
/// Deliberately conservative — pruning a live project is worse than keeping a
/// dead row for one more cycle:
/// - relative / empty paths: never missing (nothing sane to probe);
/// - UNC / network shares: never missing (an offline share is not a deleted
///   project, and probing a dead share can block for the SMB timeout);
/// - only a POSITIVE `ErrorKind::NotFound` counts as missing —
///   permission-denied or any other IO error means "can't tell", not "gone"
///   (`Path::exists()` folds every error into `false`, which pruned
///   live-but-unreadable projects);
/// - the volume root must POSITIVELY resolve (`metadata` Ok): an unplugged
///   external drive or a disconnected MAPPED network letter (`Z:\`) makes
///   the root probe error out — keep everything under it. A dead mapped
///   drive can still block for the SMB timeout, which is why the caller
///   runs this on a blocking thread (`spawn_blocking`), never on the async
///   runtime.
pub fn project_path_missing_on_disk(path: &str) -> bool {
    use std::io::ErrorKind;
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return false;
    }
    let p = std::path::Path::new(trimmed);
    if !p.is_absolute() {
        return false;
    }
    match std::fs::metadata(p) {
        Ok(_) => return false,
        Err(e) if e.kind() != ErrorKind::NotFound => return false,
        Err(_) => {}
    }
    match p.ancestors().last() {
        Some(root) if !root.as_os_str().is_empty() => std::fs::metadata(root).is_ok(),
        _ => false,
    }
}

/// Files whose presence makes a directory a dependency project: every manifest
/// and lockfile the scanners read (`ace::scanner`, the lockfile walk, the
/// headless watch list) plus the common ones they may read later. Deliberately
/// broad — a name here can only KEEP a project.
const PROJECT_MARKERS: &[&str] = &[
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "deno.json",
    "deno.jsonc",
    "deno.lock",
    "Cargo.toml",
    "Cargo.lock",
    "pyproject.toml",
    "poetry.lock",
    "uv.lock",
    "Pipfile",
    "Pipfile.lock",
    "setup.py",
    "setup.cfg",
    "go.mod",
    "go.sum",
    "go.work",
    "Gemfile",
    "Gemfile.lock",
    "composer.json",
    "composer.lock",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "gradle.lockfile",
    "pubspec.yaml",
    "pubspec.lock",
    "mix.exs",
    "mix.lock",
    "Package.swift",
    "Package.resolved",
    "Podfile",
    "Podfile.lock",
    "packages.config",
    "Directory.Packages.props",
];

/// Project-file extensions (.NET), compared case-insensitively.
const PROJECT_MARKER_EXTENSIONS: &[&str] = &["csproj", "fsproj", "vbproj", "sln"];

fn is_project_marker(name: &str) -> bool {
    let path = std::path::Path::new(name);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    PROJECT_MARKERS.iter().any(|m| m.eq_ignore_ascii_case(name))
        || PROJECT_MARKER_EXTENSIONS
            .iter()
            .any(|e| e.eq_ignore_ascii_case(ext))
        || (ext.eq_ignore_ascii_case("txt")
            && stem.to_ascii_lowercase().starts_with("requirements"))
}

/// The production probe for the orphan reconcile: the project is deleted or
/// moved ([`project_path_missing_on_disk`]), OR its directory still exists
/// but holds no manifest or lockfile at all — a leftover shell. Live
/// 2026-10-01: `D:\4DA\paddle-webhook` had been removed from the repo but its
/// untracked `node_modules` kept the directory alive, so 361 instance rows
/// and five Upgrade Plan items survived for a project that no longer exists.
///
/// Same conservatism as the missing-path probe: anything it cannot read
/// (permission error, unreadable entry, not a directory, a share) is kept.
pub fn project_gone_from_disk(path: &str) -> bool {
    project_path_missing_on_disk(path) || project_manifest_absent(path)
}

/// True only when `path` is a readable local directory with no project
/// marker among its direct entries.
fn project_manifest_absent(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return false;
    }
    let dir = std::path::Path::new(trimmed);
    if !dir.is_absolute() || !std::fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        if is_project_marker(&entry.file_name().to_string_lossy()) {
            return false;
        }
    }
    // Whatever the lockfile walk reads keeps the project: a pip-compile
    // layout pins in `requirements/*.txt` with no file at the top level, and
    // its rows were written by the walk and then deleted here as a
    // "manifest-less shell" in the same scan (fresh profile 2026-11-11:
    // pallets/flask read 55 packages, stored 0).
    crate::ace::lockfile::probe(dir).is_none()
}

/// Reconcile dependency tables against the filesystem: `prune_removed_dependencies`
/// only runs for manifests that are RE-scanned, so the rows of a project that
/// was deleted or moved persist forever (its manifest never scans again) —
/// stale deps kept grounding alerts for projects that no longer exist. Called
/// after each full ACE scan.
///
/// Covers every table the OSV matcher and the Upgrade Plan read per project,
/// including the multi-version inventory (`dependency_instances`) and its
/// graph (`dependency_edges`) — the matcher unions instance versions in, so a
/// pruned `user_dependencies` row with surviving instances still matched.
///
/// `path_missing` is injected (production: [`project_gone_from_disk`]) so
/// tests can simulate deletion. Tier-waived ledger fixture paths (canonical
/// policy: `project_inclusion` tier-2 + active waiver) are skipped — the
/// receipts ledger scans fixture stacks on purpose.
///
/// Runs in three phases — read, stat, write — with **no transaction open across the
/// filesystem calls**. It used to do all three inside one transaction, which cost twice:
///
/// - `path_missing` blocks on `std::fs::metadata` per project path, so a single dead
///   mapped network drive pinned the transaction for a full SMB timeout. In WAL mode an
///   open read transaction holds a snapshot, which stalls checkpointing for that whole
///   window — the same WAL growth this release is fixing elsewhere.
/// - A deferred transaction that reads first and writes later has to *upgrade* its lock,
///   and if another connection wrote in between SQLite returns `SQLITE_BUSY_SNAPSHOT`
///   without invoking the busy handler — `busy_timeout` cannot save it. Phase 3 therefore
///   opens `BEGIN IMMEDIATE`, which takes the write lock up front where the busy handler
///   *does* apply, so contention becomes a bounded wait instead of an immediate error.
///   With three writers on this file (GUI, `fourda-engine`, the MCP server) that is not
///   hypothetical.
pub fn prune_orphaned_project_dependencies(
    conn: &rusqlite::Connection,
    path_missing: &dyn Fn(&str) -> bool,
) -> SqliteResult<OrphanedProjectPurge> {
    const TABLES: &[&str] = &[
        "user_dependencies",
        "project_dependencies",
        "dependency_snapshots",
        "dependency_instances",
        "dependency_edges",
    ];

    // Phase 1 — collect candidate paths, then release the read snapshot.
    let mut paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    {
        let tx = conn.unchecked_transaction()?;
        for table in TABLES {
            if !table_exists(&tx, table) {
                continue;
            }
            let mut stmt = tx.prepare(&format!("SELECT DISTINCT project_path FROM {table}"))?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            paths.extend(rows.filter_map(std::result::Result::ok));
        }
        tx.commit()?;
    }

    // Phase 2 — hit the filesystem with nothing held.
    let orphaned: Vec<String> = paths
        .into_iter()
        .filter(|p| {
            // Tier-waived ledger fixtures are legitimate scan roots.
            if crate::project_inclusion::is_non_project_path(p)
                && crate::project_inclusion::tier2_waiver_active()
            {
                return false;
            }
            path_missing(p)
        })
        .collect();

    let mut counts = OrphanedProjectPurge {
        orphaned_paths: orphaned.len(),
        ..Default::default()
    };
    if orphaned.is_empty() {
        return Ok(counts);
    }

    // Phase 3 — deletes only, under an up-front write lock.
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    for path in &orphaned {
        for table in TABLES {
            if !table_exists(&tx, table) {
                continue;
            }
            let deleted = tx.execute(
                &format!("DELETE FROM {table} WHERE project_path = ?1"),
                params![path],
            )?;
            match *table {
                "user_dependencies" => counts.user_dependencies += deleted,
                "project_dependencies" => counts.project_dependencies += deleted,
                "dependency_snapshots" => counts.dependency_snapshots += deleted,
                "dependency_instances" => counts.dependency_instances += deleted,
                _ => counts.dependency_edges += deleted,
            }
        }
    }

    tx.commit()?;
    Ok(counts)
}
