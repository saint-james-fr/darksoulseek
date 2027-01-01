//! Unified library maintenance: one command writes the maintenance report pair and returns row-level health.
//!
//! The scan itself is `dss_core::library::scan`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use domain::ReleaseId;
use dss_core::App;
use dss_core::library::audit::AuditClass;
use dss_core::library::report::RunReport;
use dss_core::library::scan::ScanPhase;
use dss_core::library::tools::{CopyCandidate, FiledTrack, retag};
use dss_core::library::{FileTagWriter, LocalFileError};
use dss_core::settings::current_settings;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::tools::{
    HealthDto, ReleaseThumbDto, delete_log_path, local_error, rename_log_path, scan_dtos,
};
use crate::{Api, CommandError};

/// One maintenance scan: bulk plan dry-run, then row-level health findings, one saved report.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceDto {
    pub health: HealthDto,
    pub tag_changes: u32,
    pub deletions: u32,
    pub report_path: String,
    pub json_path: String,
    pub canceled: bool,
    /// Filed files that left the library for another app, when the settings say one takes over. They are in no list.
    pub handed_over: u32,
}

/// Takes the files another app took over out of the findings, and returns how many. The saved report keeps them: with
/// the setting off again, they are missing files again.
async fn take_handed_over(app: &App, health: &mut HealthDto) -> Result<u32, CommandError> {
    if !app.read(current_settings).await?.library_handoff {
        return Ok(0);
    }
    let missing = AuditClass::MissingFile.key();
    health.rows.retain(|row| row.class != missing);
    Ok(std::mem::take(&mut health.summary.missing_file))
}

/// The JSON half of a report. This one type writes and reads it: the file is what allows a later apply to touch the
/// paths it lists, so what is read must be what was written.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedReport {
    /// Set when the scan was release-scoped; the hub hydrates only full-library reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope_release: Option<u32>,
    health: HealthDto,
    plan: RunReport,
}

impl SavedReport {
    async fn read(path: &Path) -> Result<Self, CommandError> {
        let failed = |error: String| CommandError::Internal {
            message: format!("reading {}: {error}", path.display()),
        };
        let text = tokio::fs::read_to_string(path)
            .await
            .map_err(|error| failed(error.to_string()))?;
        serde_json::from_str(&text).map_err(|error| failed(error.to_string()))
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn release_ids_in_health(health: &HealthDto) -> Vec<i64> {
    let mut ids: HashSet<i64> = HashSet::new();
    for row in &health.rows {
        ids.insert(i64::from(row.release));
    }
    for row in &health.missing_on_disk {
        ids.insert(i64::from(row.release));
    }
    for row in &health.untracked {
        ids.insert(i64::from(row.release));
    }
    for row in &health.extra_copies {
        ids.insert(i64::from(row.release));
    }
    for row in &health.duplicates {
        ids.insert(i64::from(row.release));
    }
    for file in &health.shared {
        ids.extend(file.tracks.iter().map(|track| i64::from(track.release)));
    }
    ids.into_iter().collect()
}

async fn attach_logs_and_thumbs<D, S, C>(
    app: &Api<D, S, C>,
    mut health: HealthDto,
) -> Result<HealthDto, CommandError> {
    health.delete_log_path = delete_log_path(&app.paths).to_string_lossy().into_owned();
    health.rename_log_path = rename_log_path(&app.paths).to_string_lossy().into_owned();
    let ids = release_ids_in_health(&health);
    if ids.is_empty() {
        health.thumbs = Vec::new();
        return Ok(health);
    }
    health.thumbs = app
        .read(move |conn| {
            let mut thumbs = Vec::with_capacity(ids.len());
            for id in &ids {
                let thumb_url: Option<String> = conn
                    .query_row(
                        "SELECT thumb_url FROM releases WHERE id = ?1",
                        [*id],
                        |row| row.get(0),
                    )
                    .unwrap_or(None);
                thumbs.push(ReleaseThumbDto {
                    release: u32::try_from(*id).unwrap_or(u32::MAX),
                    thumb_url,
                });
            }
            Ok::<_, dss_core::store::StoreError>(thumbs)
        })
        .await
        .map_err(CommandError::from)?;
    Ok(health)
}

/// Reads a completed maintenance report from disk (or the newest maintenance report when `json_path` is absent).
pub async fn load_library_maintenance<D, S, C>(
    app: &Api<D, S, C>,
    json_path: Option<String>,
) -> Result<MaintenanceDto, CommandError> {
    let (json, report) = match json_path {
        Some(path) => {
            let json = crate::report::resolve_maintenance_json_path(app, &path).await?;
            let report = SavedReport::read(&json).await?;
            (json, report)
        }
        None => latest_full_report(app).await?,
    };
    let mut health = report.health;
    let handed_over = take_handed_over(app, &mut health).await?;
    Ok(MaintenanceDto {
        health: attach_logs_and_thumbs(app, health).await?,
        tag_changes: count(report.plan.tag_changes()),
        deletions: count(report.plan.deletions()),
        report_path: maintenance_markdown_path(&json)
            .to_string_lossy()
            .into_owned(),
        json_path: json.to_string_lossy().into_owned(),
        canceled: false,
        handed_over,
    })
}

async fn latest_full_report<D, S, C>(
    app: &Api<D, S, C>,
) -> Result<(PathBuf, SavedReport), CommandError> {
    let mut saw_scoped_only = false;
    for listed in crate::report::list_library_reports(app).await? {
        if listed.kind != "maintenance" {
            continue;
        }
        let path = PathBuf::from(&listed.json);
        let report = SavedReport::read(&path).await?;
        if report.scope_release.is_none() {
            return Ok((path, report));
        }
        saw_scoped_only = true;
    }
    Err(CommandError::Invalid {
        message: if saw_scoped_only {
            "no full-library maintenance report on disk yet".into()
        } else {
            "no maintenance report on disk yet".into()
        },
    })
}

fn maintenance_markdown_path(json: &Path) -> PathBuf {
    json.with_extension("md")
}

pub async fn library_maintenance<D, S, C>(
    app: &Api<D, S, C>,
    release: Option<u32>,
    progress: impl Fn(MaintenanceProgress) + Send + Sync + 'static,
) -> Result<MaintenanceDto, CommandError> {
    let canceled = app.start_cleanup();
    let progress = Arc::new(progress);
    let tick = {
        let progress = Arc::clone(&progress);
        move |phase: &str, done: u32, total: u32, status: &str| {
            progress(MaintenanceProgress {
                op: "scan".into(),
                phase: phase.into(),
                done,
                total,
                status: status.into(),
            });
        }
    };
    tick("tags", 0, 0, "running");
    let scan = app
        .scan_library(
            release.map(|id| ReleaseId(i64::from(id))),
            move || canceled.load(Ordering::Relaxed),
            {
                let tick = tick.clone();
                move |phase, done, total| {
                    let phase = match phase {
                        ScanPhase::Files => "tags",
                        ScanPhase::Folders => "health",
                    };
                    tick(phase, done, total, "running");
                }
            },
        )
        .await;
    let Some(scan) = scan.map_err(|error| {
        tick("canceled", 0, 0, "canceled");
        local_error(&error)
    })?
    else {
        tick("canceled", 0, 0, "canceled");
        return Ok(MaintenanceDto {
            health: attach_logs_and_thumbs(app, HealthDto::default()).await?,
            tag_changes: 0,
            deletions: 0,
            report_path: String::new(),
            json_path: String::new(),
            canceled: true,
            handed_over: 0,
        });
    };
    let (health, planned) = scan_dtos(scan);
    let report = SavedReport {
        scope_release: release,
        health: attach_logs_and_thumbs(app, health).await?,
        plan: planned,
    };
    let at = app.clock().now().0;
    let json = serde_json::to_string_pretty(&report).map_err(|error| CommandError::Internal {
        message: format!("rendering the maintenance report as JSON: {error}"),
    })?;
    let written = crate::report::write_report_pair(
        &app.paths,
        "maintenance",
        at,
        report.plan.to_markdown(),
        json,
    )
    .await?;
    let files = report.health.summary.filed;
    tick("done", files, files, "done");
    let mut health = report.health;
    let handed_over = take_handed_over(app, &mut health).await?;
    Ok(MaintenanceDto {
        tag_changes: count(report.plan.tag_changes()),
        deletions: count(report.plan.deletions()),
        health,
        report_path: written.markdown,
        json_path: written.json,
        canceled: false,
        handed_over,
    })
}

/// Which bulk actions from a saved report may run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceApplyOptions {
    #[serde(default = "default_apply_enabled")]
    pub retag: bool,
    #[serde(default = "default_apply_enabled")]
    pub delete_copies: bool,
    #[serde(default)]
    pub clear_stale_refs: bool,
}

/// Live Maintenance progress (scan or bulk apply) for a determinate bar that survives leaving the page.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceProgress {
    /// `scan` or `apply`.
    pub op: String,
    /// Phase within the op (`tags`, `retag`, `delete`, `clear_stale`, …).
    pub phase: String,
    /// Units finished across the whole op.
    pub done: u32,
    /// Units planned for this op.
    pub total: u32,
    /// `running`, `done`, or `canceled`.
    pub status: String,
}

/// A track of the report, by its place in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppliedTrackDto {
    pub release: u32,
    pub position: String,
}

/// What a bulk apply did, by name: the page takes exactly these rows off its lists, and a file that failed stays.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceAppliedDto {
    /// The tracks whose file was written.
    pub tagged: Vec<AppliedTrackDto>,
    /// The copies deleted, by path.
    pub deleted: Vec<String>,
    /// The tracks that no longer point at a missing or broken file.
    pub cleared: Vec<AppliedTrackDto>,
    /// Files the plan still wants to tag: refused, or not reached. Every one of them when tagging was not asked for.
    pub tag_changes_left: u32,
    /// Copies the plan still wants to delete, counted the same way.
    pub deletions_left: u32,
    /// The user stopped the pass before its end.
    pub canceled: bool,
    pub failed: Vec<String>,
}

const fn default_apply_enabled() -> bool {
    true
}

/// The filed tracks whose tags the report wants to change.
fn tracks_to_retag(tracks: Vec<FiledTrack>, plan: &RunReport) -> Vec<FiledTrack> {
    let paths: HashSet<&PathBuf> = plan
        .releases
        .iter()
        .flat_map(|release| release.changes.iter().map(|change| &change.path))
        .collect();
    tracks
        .into_iter()
        .filter(|track| paths.contains(&track.path))
        .collect()
}

/// Runs a saved report: retags the files it lists that are still filed, then deletes the copies it lists. Each copy is
/// checked again before it goes, because the report may be old (`App::delete_listed_copy`).
pub async fn apply_library_maintenance<D, S, C>(
    app: &Api<D, S, C>,
    json_path: String,
    options: MaintenanceApplyOptions,
    progress: impl Fn(MaintenanceProgress) + Send + Sync + 'static,
) -> Result<MaintenanceAppliedDto, CommandError> {
    let json_path = crate::report::resolve_maintenance_json_path(app, &json_path).await?;
    let tracks = app.filed_tracks().await?;
    let SavedReport {
        mut health, plan, ..
    } = SavedReport::read(&json_path).await?;
    take_handed_over(app, &mut health).await?;
    let candidates: Vec<&CopyCandidate> = if options.delete_copies {
        plan.releases
            .iter()
            .flat_map(|release| &release.candidates)
            .collect()
    } else {
        Vec::new()
    };
    let canceled = app.start_cleanup();
    let stale_rows: Vec<(u32, String)> = if options.clear_stale_refs {
        health
            .rows
            .iter()
            .filter(|row| row.class == "missing_file" || row.class == "unreadable")
            .map(|row| (row.release, row.position.clone()))
            .collect()
    } else {
        Vec::new()
    };
    let to_retag = if options.retag {
        tracks_to_retag(tracks, &plan)
    } else {
        Vec::new()
    };
    let planned_tags = to_retag.len();
    let tag_n = count(planned_tags);
    let del_n = count(candidates.len());
    let clear_n = count(stale_rows.len());
    let total = tag_n.saturating_add(del_n).saturating_add(clear_n);
    let progress = Arc::new(progress);
    let emit = {
        let progress = Arc::clone(&progress);
        move |phase: &str, done: u32, status: &str| {
            progress(MaintenanceProgress {
                op: "apply".into(),
                phase: phase.to_owned(),
                done: done.min(total),
                total,
                status: status.to_owned(),
            });
        }
    };
    if total > 0 {
        emit("retag", 0, "running");
    }
    let stopped = {
        let canceled = Arc::clone(&canceled);
        move || canceled.load(Ordering::Relaxed)
    };
    let retagged = tokio::task::spawn_blocking({
        let (emit, canceled) = (emit.clone(), Arc::clone(&canceled));
        let locks = app.file_locks().clone();
        move || {
            retag(&FileTagWriter, &locks, &to_retag, &canceled, &|done, _| {
                emit("retag", done, "running");
            })
        }
    })
    .await
    .map_err(|error| CommandError::Internal {
        message: format!("the pass stopped: {error}"),
    })?;
    // Recorded before anything else can fail: a file that was tagged is not read again by the next pass.
    app.record_tagged(retagged.files)
        .await
        .map_err(|error| CommandError::Internal {
            message: error.to_string(),
        })?;
    let mut failures = retagged.failed;
    let tag_changes_left = if options.retag {
        planned_tags - retagged.tagged.len() - retagged.unchanged as usize
    } else {
        plan.tag_changes()
    };

    let log = delete_log_path(&app.paths);
    let mut deleted = Vec::new();
    let mut deletions_left = plan.deletions();
    for (index, candidate) in candidates.iter().enumerate() {
        if stopped() {
            break;
        }
        let outcome = app.delete_listed_copy(candidate, &log).await;
        // A partial failure still removed the file: only its log row is missing.
        let removed = matches!(outcome, Ok(true) | Err(LocalFileError::Partial { .. }));
        if removed {
            deleted.push(candidate.path.to_string_lossy().into_owned());
        }
        if removed || outcome.is_ok() {
            deletions_left -= 1;
        }
        if let Err(error) = outcome {
            failures.push(format!("delete {}: {error}", candidate.path.display()));
        }
        emit("delete", tag_n.saturating_add(count(index + 1)), "running");
    }
    let mut cleared = Vec::new();
    if !stale_rows.is_empty() && !stopped() {
        let clear_base = tag_n.saturating_add(del_n);
        for (index, (release, position)) in stale_rows.into_iter().enumerate() {
            if stopped() {
                break;
            }
            match app
                .clear_stale_filed(
                    ReleaseId(i64::from(release)),
                    domain::Position(position.clone()),
                )
                .await
            {
                Ok(()) => cleared.push(AppliedTrackDto { release, position }),
                Err(error) => failures.push(format!("clear stale {position}: {error}")),
            }
            emit(
                "clear_stale",
                clear_base.saturating_add(count(index + 1)),
                "running",
            );
        }
    }
    let was_canceled = stopped();
    emit(
        if was_canceled { "canceled" } else { "done" },
        total,
        if was_canceled { "canceled" } else { "done" },
    );
    Ok(MaintenanceAppliedDto {
        tagged: retagged
            .tagged
            .into_iter()
            .map(|(release, position)| AppliedTrackDto {
                release: u32::try_from(release.0).unwrap_or(u32::MAX),
                position,
            })
            .collect(),
        deleted,
        cleared,
        tag_changes_left: count(tag_changes_left),
        deletions_left: count(deletions_left),
        canceled: was_canceled,
        failed: failures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report the app saved (paths shortened). Reports like it are on users' disks, so it must stay readable, and
    /// what is written today must still have the names it has.
    const SAVED: &str = include_str!("../tests/fixtures/maintenance-report.json");

    #[test]
    fn a_saved_report_is_read_back_as_it_was_written() {
        let report: SavedReport =
            serde_json::from_str(SAVED).expect("a report of an older version");
        assert_eq!((report.plan.tag_changes(), report.plan.deletions()), (2, 1));
        assert_eq!(report.plan.releases[0].missing_on_disk.len(), 1);
        assert_eq!(report.scope_release, None);

        let again = serde_json::to_string_pretty(&report).expect("it is written");
        assert_eq!(again, SAVED.trim_end());

        let scoped = serde_json::to_string(&SavedReport {
            scope_release: Some(3),
            ..report
        })
        .expect("it is written");
        let scoped: SavedReport = serde_json::from_str(&scoped).expect("it is read");
        assert_eq!(scoped.scope_release, Some(3));
    }

    #[test]
    fn apply_options_default_to_enabled() {
        let options: MaintenanceApplyOptions = serde_json::from_str("{}").expect("defaults apply");
        assert!(options.retag);
        assert!(options.delete_copies);
        assert!(!options.clear_stale_refs);
    }
}
