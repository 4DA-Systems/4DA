// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use super::*;
use crate::monitoring_briefing::BriefingItem;
use crate::test_utils::test_db;

fn advisory(
    db: &Database,
    id: &str,
    pkg: &str,
    eco: &str,
    ranges: &str,
    fixes: &str,
    aliases: &str,
    label: &str,
) {
    db.upsert_osv_advisory_with_meta(
        id,
        "summary",
        None,
        pkg,
        eco,
        Some(ranges),
        Some(fixes),
        Some("CVSS_V3"),
        Some(5.0),
        None,
        None,
        None,
        None,
        Some(aliases),
        Some(label),
    )
    .unwrap();
}

const NEXT_RANGE: &str =
    r#"[{"type":"SEMVER","events":[{"introduced":"16.4.0"},{"fixed":"16.4.5"}]}]"#;
const COOKIE_RANGE: &str =
    r#"[{"type":"SEMVER","events":[{"introduced":"0.14.0"},{"fixed":"0.18.3"}]}]"#;
const VITE_RANGE: &str = r#"[{"type":"SEMVER","events":[{"introduced":"8.3.0"},{"fixed":"8.3.3"}]},{"type":"SEMVER","events":[{"introduced":"7.0.0"},{"fixed":"7.3.7"}]},{"type":"SEMVER","events":[{"introduced":"0"},{"fixed":"6.4.4"}]}]"#;

/// The three advisories of the live 2026-12-08 brief, as the mirror stores
/// them: keyed by GHSA / RUSTSEC id, the CVE an alias.
fn seed_live_advisories(db: &Database) {
    advisory(
        db,
        "GHSA-vvgp-ww4w-46vf",
        "next",
        "npm",
        NEXT_RANGE,
        r#"["16.4.5"]"#,
        r#"["CVE-2026-119350"]"#,
        "medium",
    );
    advisory(
        db,
        "RUSTSEC-2026-0594",
        "cookie",
        "crates.io",
        COOKIE_RANGE,
        r#"["0.18.3"]"#,
        r#"["CVE-2026-140014","GHSA-8wcq-xq25-7fhm"]"#,
        "medium",
    );
    advisory(
        db,
        "GHSA-9jrq-w75r-8gcw",
        "vite",
        "npm",
        VITE_RANGE,
        r#"["8.3.3","7.3.7","6.4.4"]"#,
        r#"["CVE-2026-112945"]"#,
        "low",
    );
    advisory(
        db,
        "GHSA-9jrq-w75r-8gcw",
        "vite-plus",
        "npm",
        r#"[{"type":"SEMVER","events":[{"introduced":"0"},{"fixed":"1.1.0"}]}]"#,
        r#"["1.1.0"]"#,
        r#"["CVE-2026-112945"]"#,
        "low",
    );
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn ids_come_from_the_leading_bracket_in_any_scheme() {
    assert_eq!(
        advisory_ids("[RUSTSEC-2026-0594] cookie: Private cookie nonces can repeat"),
        ids(&["RUSTSEC-2026-0594"])
    );
    assert_eq!(
        advisory_ids("[CVE-2026-119350] Next.js: Cache poisoning of shared fallback shells"),
        ids(&["CVE-2026-119350"])
    );
    assert_eq!(
        advisory_ids("[GHSA-mfr8-8qww-v76h] next: Next.js: Information disclosure"),
        ids(&["GHSA-mfr8-8qww-v76h"])
    );
    assert_eq!(
        advisory_ids("[GO-2026-4101] golang.org/x/net: panic"),
        ids(&["GO-2026-4101"])
    );
    // A bracketed word is not an id, and a plain title names none.
    assert!(advisory_ids("[Beta] Show HN: a new bundler").is_empty());
    assert!(advisory_ids("Next.js 16.5 released").is_empty());
}

/// Live 2026-12-08: navcal runs next 16.4.3, inside 16.4.0..16.4.5. The
/// synthesis called this advisory "not your exposure".
#[test]
fn an_installed_copy_inside_the_range_is_affected_and_named() {
    let db = test_db();
    seed_live_advisories(&db);
    db.store_dependency(
        "d:/runyourempire/navcal",
        "next",
        Some("16.4.3"),
        "javascript",
        false,
        None,
    )
    .unwrap();

    let e = exposure_for_ids(&db, &ids(&["CVE-2026-119350"]));
    assert_eq!(e.state, ExposureState::Affected);
    assert_eq!(e.package.as_deref(), Some("next"));
    assert!(
        e.line.starts_with("Medium: affects next 16.4.3 in "),
        "{}",
        e.line
    );
    assert!(e.line.contains("navcal"), "{}", e.line);
    assert!(e.line.contains("(direct)"), "{}", e.line);
    assert!(e.line.contains("fix 16.4.5"), "{}", e.line);
}

/// The cookie copy is transitive (victauri pulls it through axum); the
/// RUSTSEC id in the title resolves without its CVE alias.
#[test]
fn a_transitive_copy_is_found_through_the_rustsec_id() {
    let db = test_db();
    seed_live_advisories(&db);
    db.store_transitive_dependency(
        "d:/runyourempire/victauri",
        "cookie",
        Some("0.18.1"),
        "rust",
        false,
    )
    .unwrap();

    let e = exposure_for_ids(
        &db,
        &advisory_ids("[RUSTSEC-2026-0594] cookie: Private cookie nonces"),
    );
    assert_eq!(e.state, ExposureState::Affected);
    assert!(e.line.contains("cookie 0.18.1"), "{}", e.line);
    assert!(e.line.contains("(transitive)"), "{}", e.line);
}

/// 4DA's own vite 8.3.4 is past the 8.3.3 fix; the advisory also names
/// `vite-plus`, which nothing installs and the line must not mention.
#[test]
fn copies_past_the_fix_read_as_not_affected() {
    let db = test_db();
    seed_live_advisories(&db);
    db.store_dependency("d:/4da", "vite", Some("8.3.4"), "javascript", true, None)
        .unwrap();

    let e = exposure_for_ids(&db, &ids(&["CVE-2026-112945"]));
    assert_eq!(e.state, ExposureState::Clear);
    assert_eq!(
        e.line,
        "Not affected: every installed copy of vite is outside this advisory's range."
    );
}

/// One affected copy among clean ones is still affected, and counts the
/// other exposed projects without naming them.
#[test]
fn one_exposed_project_among_clean_ones_is_affected() {
    let db = test_db();
    seed_live_advisories(&db);
    db.store_dependency("d:/4da", "vite", Some("8.3.4"), "javascript", true, None)
        .unwrap();
    db.store_dependency(
        "d:/runyourempire/navcal",
        "vite",
        Some("7.3.7"),
        "javascript",
        true,
        None,
    )
    .unwrap();
    db.store_dependency(
        "d:/runyourempire/desk/apps/bridge",
        "vite",
        Some("6.4.3"),
        "javascript",
        true,
        None,
    )
    .unwrap();

    let e = exposure_for_ids(&db, &ids(&["CVE-2026-112945"]));
    assert_eq!(e.state, ExposureState::Affected);
    assert_eq!(e.package.as_deref(), Some("vite"));
    assert!(
        e.line
            .starts_with("Low: affects vite 6.4.3 in apps/bridge (dev-only)"),
        "{}",
        e.line
    );
    assert!(!e.line.contains("more project"), "{}", e.line);
}

#[test]
fn a_known_advisory_for_an_absent_package_is_not_installed() {
    let db = test_db();
    seed_live_advisories(&db);

    let e = exposure_for_ids(&db, &ids(&["CVE-2026-119350"]));
    assert_eq!(e.state, ExposureState::NotInstalled);
    assert_eq!(e.line, "Not installed: no scanned project has next.");

    let both = exposure_for_ids(&db, &ids(&["GHSA-9jrq-w75r-8gcw"]));
    assert_eq!(
        both.line,
        "Not installed: no scanned project has vite or vite-plus."
    );
}

/// An advisory the mirror has not synced yet makes no claim either way.
#[test]
fn an_unsynced_advisory_is_unchecked() {
    let db = test_db();
    db.store_dependency(
        "d:/runyourempire/navcal",
        "next",
        Some("16.4.3"),
        "javascript",
        false,
        None,
    )
    .unwrap();
    let e = exposure_for_ids(&db, &ids(&["CVE-2026-999999"]));
    assert_eq!(e.state, ExposureState::Unchecked);
    assert!(e.package.is_none());
}

fn item(title: &str, source_type: &str) -> BriefingItem {
    BriefingItem {
        title: title.to_string(),
        source_type: source_type.to_string(),
        score: 0.7,
        signal_type: None,
        url: None,
        item_id: None,
        signal_priority: None,
        description: None,
        matched_deps: vec![],
        content_type: None,
        corroboration_count: 0,
        alt_sources: vec![],
        section: None,
        triage_reason: None,
        exposure: None,
    }
}

#[test]
fn annotation_reaches_security_items_only() {
    let db = test_db();
    seed_live_advisories(&db);
    db.store_dependency(
        "d:/runyourempire/navcal",
        "next",
        Some("16.4.3"),
        "javascript",
        false,
        None,
    )
    .unwrap();
    db.store_dependency("d:/4da", "vite", Some("8.3.4"), "javascript", true, None)
        .unwrap();

    let mut items = vec![
        item(
            "[CVE-2026-119350] Next.js: Cache poisoning of shared fallback shells",
            "cve",
        ),
        item(
            "[CVE-2026-112945] Vite: Cross origin script execution",
            "cve",
        ),
        item(
            "CVE-2026-119350 explained: what the Next.js cache bug means",
            "hackernews",
        ),
        item("[Beta] a security newsletter", "osv"),
    ];
    annotate_with(&db, &mut items);

    let next = items[0].exposure.as_ref().expect("next verdict");
    assert_eq!(next.state, ExposureState::Affected);
    assert_eq!(items[0].matched_deps, vec!["next".to_string()]);

    let vite = items[1].exposure.as_ref().expect("vite verdict");
    assert_eq!(vite.state, ExposureState::Clear);
    assert!(
        items[1].matched_deps.is_empty(),
        "a clear verdict adds no dependency pill"
    );

    assert!(
        items[2].exposure.is_none(),
        "news coverage of an advisory is not the advisory"
    );
    assert!(items[3].exposure.is_none(), "no id, no claim");
}

#[test]
fn the_verdict_serializes_for_the_window() {
    let e = ItemExposure {
        state: ExposureState::NotInstalled,
        line: "Not installed: no scanned project has next.".into(),
        package: Some("next".into()),
    };
    let v = serde_json::to_value(&e).unwrap();
    assert_eq!(v["state"], "not_installed");
    assert_eq!(v["package"], "next");
}

#[test]
fn age_falls_back_to_first_stored_when_the_source_has_no_date() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE source_items (id INTEGER PRIMARY KEY, published_at TEXT, created_at TEXT NOT NULL);
         INSERT INTO source_items VALUES (1, NULL, datetime('now', '-48 days'));
         INSERT INTO source_items VALUES (2, datetime('now', '-15 days'), datetime('now', '-1 days'));
         INSERT INTO source_items VALUES (3, NULL, datetime('now'));",
    )
    .unwrap();
    let ages = item_ages(&conn, &[1, 2, 3, 4]);
    assert_eq!(
        ages.get(&1).map(ItemAge::phrase).as_deref(),
        Some("first seen 48 days ago")
    );
    assert_eq!(
        ages.get(&2).map(ItemAge::phrase).as_deref(),
        Some("15 days old"),
        "the publish date wins over first stored"
    );
    assert_eq!(
        ages.get(&3).map(ItemAge::phrase).as_deref(),
        Some("first seen today")
    );
    assert!(!ages.contains_key(&4));
    let dated = |days| ItemAge { days, dated: true };
    assert_eq!(dated(0).phrase(), "published today");
    assert_eq!(dated(1).phrase(), "1 day old");
    assert_eq!(
        ItemAge {
            days: 1,
            dated: false
        }
        .phrase(),
        "first seen 1 day ago"
    );
}

/// The synthesis prompt states each signal's age and, for an advisory, the
/// matcher's verdict, so "overnight" and "not your exposure" are no longer
/// the model's guesses (live 2026-12-08).
#[test]
fn prompt_signals_carry_age_and_exposure() {
    let mut next = item("[CVE-2026-119350] Next.js: Cache poisoning", "cve");
    next.item_id = Some(7);
    next.matched_deps = vec!["next".into()];
    next.description = Some("third-party body text".into());
    next.exposure = Some(ItemExposure {
        state: ExposureState::Affected,
        line: "Medium: affects next 16.4.3 in runyourempire/navcal (direct); fix 16.4.5.".into(),
        package: Some("next".into()),
    });
    let mut news = item("Rust 1.95 released", "hackernews");
    news.item_id = Some(8);
    news.signal_priority = Some("low".into());
    let ages = std::collections::HashMap::from([
        (
            7,
            ItemAge {
                days: 15,
                dated: false,
            },
        ),
        (
            8,
            ItemAge {
                days: 0,
                dated: true,
            },
        ),
    ]);

    let text = crate::monitoring_briefing::synthesis_item_lines(
        &[next.clone(), news.clone()],
        false,
        &ages,
    );
    assert_eq!(
        text,
        [
            "1. [CVE-2026-119350] Next.js: Cache poisoning --  (via cve, touches: next, first seen 15 days ago)",
            "   EXPOSURE: Medium: affects next 16.4.3 in runyourempire/navcal (direct); fix 16.4.5.",
            "2. [LOW] Rust 1.95 released --  (via hackernews, published today)",
        ]
        .join("\n")
    );
    // The body follows the body policy; the exposure line does not.
    let with_body = crate::monitoring_briefing::synthesis_item_lines(&[next], true, &ages);
    assert!(
        with_body.contains("-- third-party body text (via cve"),
        "{with_body}"
    );
    assert!(with_body.contains("EXPOSURE: Medium"), "{with_body}");
}

/// LIVE: rebuild a morning brief from a REAL database snapshot and print each
/// security item's verdict, the chains the brief keeps and, with
/// `FOURDA_BRIEF_LIVE=1`, one synthesis by the configured model. Pick the items
/// with `FOURDA_BRIEF_ITEM_IDS=170689,170734,170065` (the 2026-12-08 brief);
/// otherwise the last 36 hours' relevant items. Run with
/// `FOURDA_DB_PATH=<snapshot>/4da.db cargo test --lib live_snapshot_brief_exposure -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "reads a real database snapshot (and, with FOURDA_BRIEF_LIVE, calls the configured LLM)"]
async fn live_snapshot_brief_exposure() {
    if std::env::var("FOURDA_DB_PATH").is_err() {
        return;
    }
    let db = crate::get_database().expect("open snapshot");
    let to_item = |id: i64, title: String, source_type: String, url: Option<String>| BriefingItem {
        item_id: Some(id),
        url,
        ..item(&title, &source_type)
    };
    let raw: Vec<BriefingItem> = match std::env::var("FOURDA_BRIEF_ITEM_IDS") {
        Ok(list) => list
            .split(',')
            .filter_map(|s| s.trim().parse::<i64>().ok())
            .filter_map(|id| db.get_source_item_by_id(id).ok().flatten())
            .map(|i| to_item(i.id, i.title, i.source_type, i.url))
            .collect(),
        Err(_) => db
            .get_relevant_items_since(
                chrono::Utc::now() - chrono::Duration::hours(36),
                0.35,
                25,
                "en",
            )
            .expect("items")
            .into_iter()
            .map(|i| to_item(i.id, i.title, i.source_type, i.url))
            .collect(),
    };
    println!("raw items: {}", raw.len());
    let briefing = crate::monitoring_briefing::build_enriched_briefing(raw, "en", true);
    for i in &briefing.items {
        println!("ITEM [{}] {}", i.source_type, i.title);
        if let Some(e) = &i.exposure {
            println!("   {:?}: {}", e.state, e.line);
        }
        if !i.matched_deps.is_empty() {
            println!("   deps: {:?}", i.matched_deps);
        }
    }
    for c in &briefing.escalating_chains {
        println!("CHAIN {} ({}): {}", c.name, c.phase, c.action);
    }
    for a in &briefing.preemption_alerts {
        println!(
            "ALERT [{}] {} persistent={}",
            a.urgency, a.title, a.persistent_unchanged
        );
    }
    // The signal list exactly as the synthesis prompt carries it (titles only,
    // the strictest body policy).
    let ids: Vec<i64> = briefing.items.iter().filter_map(|i| i.item_id).collect();
    let ages = crate::open_db_connection()
        .map(|conn| item_ages(&conn, &ids))
        .unwrap_or_default();
    println!(
        "--- PROMPT SIGNALS
{}",
        crate::monitoring_briefing::synthesis_item_lines(&briefing.items, false, &ages)
    );
    if std::env::var("FOURDA_BRIEF_LIVE").is_ok() {
        let result = crate::monitoring_briefing::synthesize_morning_briefing(&briefing)
            .await
            .expect("synthesis runs");
        println!("--- SYNTHESIS\n{}", result.prose);
    }
}
