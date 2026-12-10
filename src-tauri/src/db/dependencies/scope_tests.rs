// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Tests for the active-root scope on the `user_dependencies` readers, the
//! stale-row prune, and `dependency_alerts.project_path` (2026-09-04 ACE
//! input-hygiene fix).

use crate::db::dependencies::types::DependencyAlert;
use crate::test_utils::test_db;

/// `git_signals` is an ACE table (`ace::db::migrate`), not part of the main
/// schema `test_db()` runs, so each test creates it.
fn with_git_signals(db: &crate::db::Database) {
    let conn = db.conn.lock();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS git_signals (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            repo_path TEXT NOT NULL,
            commit_hash TEXT,
            timestamp TEXT DEFAULT (datetime('now'))
        );",
    )
    .unwrap();
}

fn active_root(db: &crate::db::Database, repo: &str) {
    let conn = db.conn.lock();
    conn.execute(
        "INSERT INTO git_signals (repo_path, commit_hash) VALUES (?1, 'deadbeef')",
        [repo],
    )
    .unwrap();
}

fn names(deps: &[crate::db::StoredDependency]) -> Vec<&str> {
    let mut v: Vec<&str> = deps.iter().map(|d| d.package_name.as_str()).collect();
    v.sort_unstable();
    v
}

/// `detected_projects` is an ACE table too — the second, dormancy-blind
/// route into the audit scope (AD-043).
fn with_detected_projects(db: &crate::db::Database) {
    let conn = db.conn.lock();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS detected_projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            languages TEXT, frameworks TEXT, dependencies TEXT,
            last_activity TEXT, detection_confidence REAL DEFAULT 0.5,
            scratch INTEGER NOT NULL DEFAULT 0,
            created_at TEXT DEFAULT (datetime('now')),
            updated_at TEXT DEFAULT (datetime('now'))
        );",
    )
    .unwrap();
}

fn detected_project(db: &crate::db::Database, path: &str) {
    let conn = db.conn.lock();
    conn.execute(
        "INSERT OR IGNORE INTO detected_projects (path, name, last_activity)
         VALUES (?1, 'proj', '2025-11-01T00:00:00Z')",
        [path],
    )
    .unwrap();
}

/// THE live defect (2026-09-08, after #649 activated). The lockfile walk
/// indexed `C:\Users\Administrator\Documents\navcal` — 707 rows, 92 of those
/// packages carrying npm advisories — and the audit reader dropped every one
/// of them, because `active_repo_roots` asks "did you commit here in 60
/// days" and a dormant project fails that BY DEFINITION. Measured on a
/// snapshot of the founder DB: one active root (`D:\4DA`), navcal has zero
/// `git_signals` rows, 707 rows dropped and 3,043 kept. So the matcher never
/// saw the dormant project, no alert existed, and `collapse_dormant_alerts`
/// had nothing to summarise — the notice could never fire.
#[test]
fn a_detected_dormant_project_reaches_the_audit_reader() {
    let db = test_db();
    with_git_signals(&db);
    with_detected_projects(&db);
    active_root(&db, "/projects/myapp");
    detected_project(&db, "/projects/navcal");

    db.store_dependency(
        "/projects/myapp",
        "tokio",
        Some("1.35.0"),
        "rust",
        false,
        None,
    )
    .unwrap();
    db.store_dependency(
        "/projects/navcal",
        "lodash",
        Some("4.17.20"),
        "npm",
        false,
        None,
    )
    .unwrap();

    let auditable = db.get_auditable_user_dependencies().unwrap();
    assert_eq!(
        names(&auditable),
        vec!["lodash", "tokio"],
        "a dormant project you OWN is audited; it is just never urgent"
    );
}

/// The negative half, and the 2026-09-04 hole that must stay shut: a nested
/// third-party clone contributed 1,811 rows and every rkyv advisory. Such a
/// clone is skipped by `repo_identity` in both walks, so it never becomes a
/// `detected_projects` row — and therefore neither route admits it.
#[test]
fn an_undetected_foreign_checkout_is_still_out_of_scope() {
    let db = test_db();
    with_git_signals(&db);
    with_detected_projects(&db);
    active_root(&db, "/projects/myapp");
    detected_project(&db, "/projects/myapp");

    db.store_dependency(
        "/projects/myapp",
        "tokio",
        Some("1.35.0"),
        "rust",
        false,
        None,
    )
    .unwrap();
    db.store_dependency(
        "/projects/vendored-clone",
        "rkyv",
        Some("0.7.42"),
        "rust",
        false,
        None,
    )
    .unwrap();

    let auditable = db.get_auditable_user_dependencies().unwrap();
    assert_eq!(
        names(&auditable),
        vec!["tokio"],
        "no git activity AND no detected-project row -> not the user's code"
    );
}

/// The "what are you working on" reader keeps the strict active scope — the
/// widening is for the audit path only.
#[test]
fn the_relevant_reader_stays_strictly_active_scoped() {
    let db = test_db();
    with_git_signals(&db);
    with_detected_projects(&db);
    active_root(&db, "/projects/myapp");
    detected_project(&db, "/projects/navcal");

    db.store_dependency(
        "/projects/myapp",
        "tokio",
        Some("1.35.0"),
        "rust",
        false,
        None,
    )
    .unwrap();
    db.store_dependency(
        "/projects/navcal",
        "lodash",
        Some("4.17.20"),
        "npm",
        false,
        None,
    )
    .unwrap();

    let relevant = db.get_relevant_user_dependencies().unwrap();
    assert_eq!(
        names(&relevant),
        vec!["tokio"],
        "a dead repo is not what you are working on"
    );
}

#[test]
fn auditable_and_relevant_readers_are_scoped_to_active_repo_roots() {
    let db = test_db();
    with_git_signals(&db);
    active_root(&db, "/projects/myapp");
    // Active project: direct + transitive.
    db.store_dependency(
        "/projects/myapp",
        "tokio",
        Some("1.35.0"),
        "rust",
        false,
        None,
    )
    .unwrap();
    db.store_transitive_dependency("/projects/myapp", "mio", Some("1.0.2"), "rust", false)
        .unwrap();
    // A project with NO commit in 60 days (no git_signals root at all): the
    // live case was a nested third-party clone contributing 1,811 rows and
    // every rkyv advisory.
    db.store_dependency(
        "/projects/dormant",
        "rkyv",
        Some("0.7.42"),
        "rust",
        false,
        None,
    )
    .unwrap();
    db.store_transitive_dependency(
        "/projects/dormant",
        "bytecheck",
        Some("0.6.11"),
        "rust",
        false,
    )
    .unwrap();

    let auditable = db.get_auditable_user_dependencies().unwrap();
    assert_eq!(names(&auditable), vec!["mio", "tokio"]);
    let relevant = db.get_relevant_user_dependencies().unwrap();
    assert_eq!(names(&relevant), vec!["tokio"]);
}

#[test]
fn readers_fall_back_to_every_row_when_no_active_root_exists() {
    let db = test_db();
    with_git_signals(&db);
    // Table present but empty (first run: git analysis has not written yet).
    db.store_dependency("/projects/a", "tokio", Some("1.35.0"), "rust", false, None)
        .unwrap();
    db.store_dependency(
        "/projects/b",
        "react",
        Some("19.0.0"),
        "javascript",
        false,
        None,
    )
    .unwrap();
    assert_eq!(
        names(&db.get_auditable_user_dependencies().unwrap()),
        vec!["react", "tokio"],
        "first run: unscoped (and logged as dep_scope_degraded), never empty"
    );
    assert_eq!(
        names(&db.get_relevant_user_dependencies().unwrap()),
        vec!["react", "tokio"]
    );
}

#[test]
fn readers_tolerate_a_missing_git_signals_table() {
    // Pre-ACE-migration database: the scope query cannot run; fall back.
    let db = test_db();
    db.store_dependency("/projects/a", "tokio", Some("1.35.0"), "rust", false, None)
        .unwrap();
    assert_eq!(
        names(&db.get_auditable_user_dependencies().unwrap()),
        vec!["tokio"]
    );
}

#[test]
fn stale_rows_are_pruned_when_absent_from_lockfile_and_manifest() {
    let db = test_db();
    // Lowercase, forward-slash: the canonical storage form on every platform
    // (Windows lowercases; Linux preserves case), so the manual
    // project_dependencies insert below keys identically.
    let project = "/projects/app";
    // Lockfile rows from a previous scan.
    db.store_transitive_dependency(project, "old_transitive", Some("0.1.0"), "rust", false)
        .unwrap();
    db.store_transitive_dependency(project, "mio", Some("1.0.2"), "rust", false)
        .unwrap();
    db.store_dependency(project, "tokio", Some("1.35.0"), "rust", false, None)
        .unwrap();
    // A manifest-declared dep the lockfile does not list (e.g. an
    // import-scraped or version-less manifest row synced from
    // project_dependencies) — declared there, so it must survive.
    db.store_manifest_dependency(
        project,
        "declared_only",
        None,
        "rust",
        false,
        true,
        "manifest",
    )
    .unwrap();
    {
        let conn = db.conn.lock();
        conn.execute(
            "INSERT INTO project_dependencies (project_path, manifest_type, package_name, language)
             VALUES ('/projects/app', 'cargotoml', 'declared_only', 'rust')",
            [],
        )
        .unwrap();
    }
    // Another ecosystem in the same project must be untouched.
    db.store_dependency(project, "react", Some("19.0.0"), "javascript", false, None)
        .unwrap();

    let current = vec!["Tokio".to_string(), "mio".to_string()];
    let removed = db
        .prune_stale_user_dependencies(project, "rust", &current)
        .unwrap();
    assert_eq!(
        removed, 1,
        "only the package the lockfile no longer resolves"
    );

    let remaining = db.get_project_dependencies(project).unwrap();
    assert_eq!(
        names(&remaining),
        vec!["declared_only", "mio", "react", "tokio"]
    );
}

#[test]
fn prune_is_a_noop_on_an_empty_lockfile_list() {
    let db = test_db();
    db.store_dependency("/p", "tokio", Some("1.0.0"), "rust", false, None)
        .unwrap();
    assert_eq!(
        db.prune_stale_user_dependencies("/p", "rust", &[]).unwrap(),
        0
    );
    assert_eq!(db.get_project_dependencies("/p").unwrap().len(), 1);
}

fn alert(pkg: &str, project_path: Option<&str>) -> DependencyAlert {
    DependencyAlert {
        id: 0,
        package_name: pkg.to_string(),
        ecosystem: "rust".to_string(),
        alert_type: "audit".to_string(),
        severity: "high".to_string(),
        title: format!("RUSTSEC-2026-0001: {pkg}"),
        description: None,
        affected_versions: None,
        source_url: None,
        source_item_id: None,
        detected_at: String::new(),
        resolved_at: None,
        project_path: project_path.map(String::from),
    }
}

#[test]
fn alerts_record_the_audited_project_path_and_backfill_it() {
    let db = test_db();
    let id = db.store_dependency_alert(&alert("rkyv", None)).unwrap();
    assert!(id > 0);
    assert_eq!(db.get_active_alerts().unwrap()[0].project_path, None);

    // The same advisory reported again WITH a path: the existing row learns
    // it (no duplicate row).
    assert_eq!(
        db.store_dependency_alert(&alert("rkyv", Some("d:/proj/app")))
            .unwrap(),
        0
    );
    let active = db.get_active_alerts().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].project_path.as_deref(), Some("d:/proj/app"));

    // A fresh alert stores its path on insert.
    db.store_dependency_alert(&alert("bytes", Some("d:/other")))
        .unwrap();
    let bytes = db
        .get_active_alerts()
        .unwrap()
        .into_iter()
        .find(|a| a.package_name == "bytes")
        .unwrap();
    assert_eq!(bytes.project_path.as_deref(), Some("d:/other"));
}

/// v30: excluded projects' rows are retired at startup (the walks skip the
/// path, so nothing else ever revisits them), and alerts with no remaining
/// dependency behind them go with them.
#[test]
fn excluded_project_rows_and_orphan_alerts_are_purged() {
    let db = test_db();
    let conn = db.conn.lock();
    conn.execute_batch(
        "INSERT INTO user_dependencies (project_path, package_name, version, ecosystem, is_dev, is_direct, detected_at, last_seen_at)
         VALUES ('c:/users/me/documents/navcal/vercel-workflow', 'rkyv', '0.7.45', 'rust', 0, 1, datetime('now'), datetime('now')),
                ('d:/4da/src-tauri', 'bytes', '1.10.1', 'rust', 0, 0, datetime('now'), datetime('now'));
         INSERT INTO project_dependencies (project_path, manifest_type, package_name, language)
         VALUES ('c:/users/me/documents/navcal/vercel-workflow', 'cargo', 'rkyv', 'rust'),
                ('d:/4da/src-tauri', 'cargo', 'tokio', 'rust');
         INSERT INTO dependency_alerts (package_name, ecosystem, alert_type, severity, title, project_path)
         VALUES ('rkyv', 'crates.io', 'cve', 'HIGH', 'rkyv unsound', NULL),
                ('bytes', 'crates.io', 'cve', 'HIGH', 'bytes overflow', 'd:/4da/src-tauri'),
                ('leftpad', 'npm', 'cve', 'LOW', 'never in the graph', NULL),
                ('serde', 'crates.io', 'cve', 'LOW', 'stamped with the excluded path', 'c:/users/me/documents/navcal/vercel-workflow');",
    )
    .unwrap();
    // Stored as the user typed it (backslashes, mixed case): comparison_form on both sides.
    let excluded = vec![r"C:\Users\me\Documents\navcal\vercel-workflow".to_string()];
    let counts = crate::db::purge_excluded_project_rows(&conn, &excluded).unwrap();
    assert_eq!(
        counts.user_dependencies, 1,
        "the foreign clone's dependency row"
    );
    assert_eq!(
        counts.project_dependencies, 1,
        "the foreign clone's manifest row"
    );
    assert_eq!(
        counts.alerts, 3,
        "rkyv (now orphaned), leftpad (never in the graph), serde (excluded path)"
    );
    let left: Vec<String> = conn
        .prepare("SELECT package_name FROM dependency_alerts ORDER BY package_name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(
        left,
        vec!["bytes".to_string()],
        "an alert with a live dependency behind it stays"
    );
    let kept: i64 = conn
        .query_row("SELECT COUNT(*) FROM user_dependencies", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 1, "the user's own rows are untouched");
    let none = crate::db::purge_excluded_project_rows(&conn, &[]).unwrap();
    assert_eq!(
        none.total(),
        0,
        "no exclusions, no work — orphans are not this function's job"
    );
}

/// 2026-10-02: the installed inventory of an excluded project outlived the
/// exclusion too (5,081 instances, 7,219 edges on the live box). Edges keep
/// the RAW path, so both storage forms must match the exclusion.
#[test]
fn excluded_project_inventory_is_purged() {
    let db = test_db();
    let conn = db.conn.lock();
    conn.execute_batch(
        "INSERT INTO dependency_instances (project_path, ecosystem, package_name, version, is_direct, is_dev, scope, detected_at)
         VALUES ('c:/users/me/documents/old-app', 'npm', 'react', '18.2.0', 1, 0, 'runtime', datetime('now')),
                ('d:/4da', 'npm', 'react', '19.3.0', 1, 0, 'runtime', datetime('now'));
         INSERT INTO dependency_edges (project_path, ecosystem, parent_package, parent_version, child_package, child_version, scope, detected_at)
         VALUES ('C:\\Users\\me\\Documents\\old-app', 'javascript', 'react', '18.2.0', 'loose-envify', '1.4.0', 'runtime', datetime('now')),
                ('D:\\4DA', 'javascript', 'react', '19.3.0', 'scheduler', '0.27.0', 'runtime', datetime('now'));",
    )
    .unwrap();
    let excluded = vec![r"C:\Users\me\Documents\old-app".to_string()];
    let counts = crate::db::purge_excluded_project_rows(&conn, &excluded).unwrap();
    assert_eq!(counts.inventory, 2, "one instance and one edge");
    let left: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM dependency_instances) + (SELECT COUNT(*) FROM dependency_edges)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 2, "the included project's inventory is untouched");
}

/// The purge reads before it deletes. In a deferred transaction that DELETE
/// had to upgrade a read snapshot while another connection held the write
/// lock, and SQLite refuses the upgrade with SQLITE_BUSY at once, without the
/// busy handler: "database is locked" at 3 of 4 GUI start-ups on 2026-12-08/09.
/// With the write lock taken up front the purge waits for the other writer.
#[test]
fn excluded_purge_waits_for_a_concurrent_writer_instead_of_failing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("purge.db");
    let open = || {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        c
    };
    let conn = open();
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE user_dependencies (project_path TEXT, package_name TEXT);
         CREATE TABLE project_dependencies (project_path TEXT, package_name TEXT);
         CREATE TABLE dependency_alerts (package_name TEXT, project_path TEXT);
         INSERT INTO project_dependencies VALUES
             ('c:/users/me/documents/old-app', 'rkyv'), ('d:/4da/src-tauri', 'tokio');",
    )
    .unwrap();

    let other = open();
    let (held, wait_held) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        other
            .execute_batch(
                "BEGIN IMMEDIATE;
                 INSERT INTO user_dependencies VALUES ('d:/4da/src-tauri', 'serde');",
            )
            .unwrap();
        held.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        other.execute_batch("COMMIT").unwrap();
    });
    wait_held.recv().unwrap();

    let excluded = vec![r"C:\Users\me\Documents\old-app".to_string()];
    let counts = crate::db::purge_excluded_project_rows(&conn, &excluded)
        .expect("the purge waits for the other writer instead of failing with SQLITE_BUSY");
    writer.join().unwrap();
    assert_eq!(counts.project_dependencies, 1, "the excluded project's row");
    let kept: Vec<String> = conn
        .prepare("SELECT project_path FROM project_dependencies")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(kept, vec!["d:/4da/src-tauri".to_string()]);
}

/// AD-046: a transitive row's `is_dev` follows the lockfile's LATEST verdict,
/// in both directions; a row the manifest marked direct keeps the manifest's.
/// The old `MIN(existing, new)` could only ever clear the flag — every row was
/// written 0 before the npm walk knew better, so none could become dev-only.
#[test]
fn transitive_dev_verdict_follows_the_lockfile_but_never_overrides_a_direct_row() {
    let db = test_db();
    let project = "/projects/webhook";
    let is_dev = |name: &str| {
        db.get_project_dependencies(project)
            .unwrap()
            .into_iter()
            .find(|d| d.package_name == name)
            .unwrap_or_else(|| panic!("{name} row"))
            .is_dev
    };

    db.store_transitive_dependency(project, "sandbox", Some("3.1.2"), "npm", false)
        .unwrap();
    db.store_transitive_dependency(project, "sandbox", Some("3.1.2"), "npm", true)
        .unwrap();
    assert!(
        is_dev("sandbox"),
        "a transitive recorded runtime heals to dev-only"
    );
    db.store_transitive_dependency(project, "sandbox", Some("3.1.2"), "npm", false)
        .unwrap();
    assert!(!is_dev("sandbox"), "and back, once a runtime path appears");

    db.store_manifest_dependency(
        project,
        "vercel",
        Some("54.20.1"),
        "npm",
        true,
        true,
        "manifest",
    )
    .unwrap();
    db.store_transitive_dependency(project, "vercel", Some("54.20.1"), "npm", false)
        .unwrap();
    assert!(
        is_dev("vercel"),
        "the manifest owns a direct row's dev flag"
    );
}
