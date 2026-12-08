// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! What a security item in the morning brief means for the user's installs.
//!
//! A registry advisory (an osv / cve / ghsa row) reaches the brief as a title.
//! Whether the user is exposed is not the model's call, and not a guess from a
//! dependency list: the scorer's security lane and the Preemption tab both ask
//! [`crate::scoring::security_verdict::matcher_verdict`], which checks every
//! installed copy in every scanned project against the advisory's stored
//! ranges. This module asks the same question for each security item and
//! writes the answer as one line that the brief window shows and the synthesis
//! prompt carries.
//!
//! Live 2026-12-08: the brief listed advisories for Next.js, cookie and Vite,
//! and its synthesis said "none are in your installed dependency list --
//! they're industry news, not your exposure". The scorer had marked all three
//! affected (next 16.4.3 in navcal, vite 6.4.3 in a sibling bridge app, cookie
//! 0.18.1 in victauri), and Preemption listed all three. The brief carried only
//! the titles and a 60-name sample of direct runtime dependencies, and the
//! model read the sample as the whole inventory.

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::osv::advisory_match::exposure_for_advisory;
use crate::osv::types::StoredAdvisory;
use crate::scoring::security_verdict::{matcher_verdict, SecurityVerdict};

/// Source types whose rows are registry advisories.
pub(crate) fn is_security_source(source_type: &str) -> bool {
    matches!(source_type, "osv" | "cve" | "github_advisory" | "ghsa")
}

/// The class of a verdict, for the window's styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExposureState {
    /// An installed copy is inside the advisory's affected range.
    Affected,
    /// Every installed copy is outside the range.
    Clear,
    /// The advisory is known, but no scanned project installs its package.
    NotInstalled,
    /// Copies exist, but none has a version the range can decide.
    Undecided,
    /// The advisory is not in the synced advisory data yet.
    Unchecked,
}

/// The exposure line a security item carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemExposure {
    pub state: ExposureState,
    /// One sentence of fact.
    pub line: String,
    /// The package the advisory is about, when the advisory data names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
}

/// The advisory ids a security item's title names: the leading `[ID]` the
/// osv and cve adapters write (any scheme: RUSTSEC, PYSEC, GO, GHSA, CVE),
/// then any GHSA or CVE id elsewhere in the title.
pub(crate) fn advisory_ids(title: &str) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some((id, _)) = title
        .trim_start()
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
    {
        let id = id.trim();
        if is_advisory_id(id) {
            ids.push(id.to_string());
        }
    }
    crate::monitoring_briefing::extract_ids_from_text(title, &mut ids);
    ids
}

/// `SCHEME-rest`: an upper-case scheme and a rest that holds a digit
/// (`RUSTSEC-2026-0594`, `GO-2026-1234`, `GHSA-8wcq-xq25-7fhm`).
fn is_advisory_id(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once('-') else {
        return false;
    };
    (2..=8).contains(&scheme.len())
        && scheme.chars().all(|c| c.is_ascii_uppercase())
        && !rest.is_empty()
        && rest.len() <= 32
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && rest.chars().any(|c| c.is_ascii_digit())
}

/// The verdict for the advisory `ids` name, against every installed copy.
pub(crate) fn exposure_for_ids(db: &Database, ids: &[String]) -> ItemExposure {
    let mut rows: Vec<StoredAdvisory> = Vec::new();
    for id in ids {
        for row in db.get_osv_advisories_by_id(id).unwrap_or_default() {
            if !rows.iter().any(|r| r.id == row.id) {
                rows.push(row);
            }
        }
    }
    if rows.is_empty() {
        return ItemExposure {
            state: ExposureState::Unchecked,
            line: "Exposure unchecked: this advisory is not in 4DA's synced advisory data yet."
                .to_string(),
            package: None,
        };
    }
    // One advisory can name several packages (Vite's GHSA names `vite` and
    // `vite-plus`); say which ones the user actually has.
    let exposures: Vec<_> = rows
        .iter()
        .map(|row| (row, exposure_for_advisory(db, row)))
        .collect();
    let named = distinct(rows.iter().map(|r| r.package_name.as_str()));
    let installed = distinct(
        exposures
            .iter()
            .filter(|(_, e)| e.copies_checked > 0)
            .map(|(r, _)| r.package_name.as_str()),
    );

    let Some(verdict) = matcher_verdict(db, ids) else {
        return ItemExposure {
            state: ExposureState::NotInstalled,
            line: format!(
                "Not installed: no scanned project has {}.",
                named.join(" or ")
            ),
            package: named.first().cloned(),
        };
    };
    let package = verdict
        .worst_copy()
        .and_then(|worst| {
            exposures
                .iter()
                .find(|(_, e)| e.confirmed.contains(worst))
                .map(|(r, _)| r.package_name.clone())
        })
        .or_else(|| installed.first().cloned())
        .or_else(|| named.first().cloned());
    let name = package.clone().unwrap_or_default();
    let (state, line) = match verdict.affected {
        Some(true) => (ExposureState::Affected, affected_line(&name, &verdict)),
        Some(false) => (
            ExposureState::Clear,
            format!(
                "Not affected: every installed copy of {} is outside this advisory's range.",
                installed.join(" and ")
            ),
        ),
        None => (
            ExposureState::Undecided,
            format!(
                "Installed, version not checked: no copy of {} has a resolved version.",
                installed.join(" or ")
            ),
        ),
    };
    ItemExposure {
        state,
        line,
        package,
    }
}

/// "Medium: affects next 16.4.3 in runyourempire/navcal (direct); fix 16.4.5."
fn affected_line(package: &str, verdict: &SecurityVerdict) -> String {
    let Some(worst) = verdict.worst_copy() else {
        return format!("Affects {package}.");
    };
    let place = crate::privacy_egress::project_label(&worst.project_path);
    if verdict.maintenance_only {
        return format!("Maintenance notice, not a vulnerability: {package} in {place}.");
    }
    let path = verdict.path_label().unwrap_or("installed");
    let mut line = format!(
        "affects {package} {} in {place} ({path})",
        worst.installed_version
    );
    match verdict.exposed_projects().len().saturating_sub(1) {
        0 => {}
        1 => line.push_str(" and 1 more project"),
        n => line.push_str(&format!(" and {n} more projects")),
    }
    match verdict.fixed_version.as_deref() {
        Some(fix) => line.push_str(&format!("; fix {fix}")),
        None => line.push_str("; no fix published"),
    }
    match verdict.tier {
        Some(tier) => format!("{}: {line}.", capitalized(tier)),
        None => format!("{}.", capitalized(&line)),
    }
}

fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn distinct<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        if !out.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            out.push(name.to_string());
        }
    }
    out
}

/// Attach the verdict to every security item, and name the package on an
/// affected one so the window shows it and the groundedness gate admits it.
/// No database, no lines: an absent verdict makes no claim either way.
pub(crate) fn annotate_security_items(items: &mut [crate::monitoring_briefing::BriefingItem]) {
    if !items.iter().any(|i| is_security_source(&i.source_type)) {
        return;
    }
    let Ok(db) = crate::get_database() else {
        return;
    };
    annotate_with(db, items);
}

pub(crate) fn annotate_with(db: &Database, items: &mut [crate::monitoring_briefing::BriefingItem]) {
    for item in items
        .iter_mut()
        .filter(|i| is_security_source(&i.source_type))
    {
        let ids = advisory_ids(&item.title);
        if ids.is_empty() {
            continue;
        }
        let exposure = exposure_for_ids(db, &ids);
        if exposure.state == ExposureState::Affected {
            if let Some(package) = &exposure.package {
                if !item
                    .matched_deps
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(package))
                {
                    item.matched_deps.insert(0, package.clone());
                }
            }
        }
        item.exposure = Some(exposure);
    }
}

/// How old a brief item is, in whole days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ItemAge {
    pub days: i64,
    /// The source gave a publish date. Without one (cve rows) the age runs
    /// from when 4DA first stored the row, and the item may be older still.
    pub dated: bool,
}

impl ItemAge {
    /// "published today" / "1 day old" / "19 days old", or for an undated
    /// row "first seen today" / "first seen 18 days ago".
    pub(crate) fn phrase(&self) -> String {
        match (self.dated, self.days) {
            (true, 0) => "published today".to_string(),
            (true, 1) => "1 day old".to_string(),
            (true, n) => format!("{n} days old"),
            (false, 0) => "first seen today".to_string(),
            (false, 1) => "first seen 1 day ago".to_string(),
            (false, n) => format!("first seen {n} days ago"),
        }
    }
}

/// The age of each source row, from its publish date or, when the source
/// gives none, from when 4DA first stored it.
pub(crate) fn item_ages(
    conn: &rusqlite::Connection,
    ids: &[i64],
) -> std::collections::HashMap<i64, ItemAge> {
    if ids.is_empty() {
        return std::collections::HashMap::new();
    }
    let placeholders = vec!["?"; ids.len()].join(",");
    let sql = format!(
        "SELECT id,
                CAST(julianday('now') - julianday(COALESCE(published_at, created_at)) AS INTEGER),
                published_at IS NOT NULL
           FROM source_items WHERE id IN ({placeholders})"
    );
    conn.prepare(&sql)
        .and_then(|mut stmt| {
            stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })
            .map(|rows| {
                rows.flatten()
                    .filter_map(|(id, days, dated)| {
                        days.map(|d| {
                            (
                                id,
                                ItemAge {
                                    days: d.max(0),
                                    dated,
                                },
                            )
                        })
                    })
                    .collect()
            })
        })
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "briefing_exposure_tests.rs"]
mod tests;
