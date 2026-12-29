//! 读时纯粹时间段机械切片：直接基于 `.state/projects/*.json` 在内存中应用树结构消融与时间范围过滤。

use crate::params::MemoryRecentQueryParams;
use asset_core::contracts::{AppError, AppResult};

use crate::model::{
    MemoryTreeNode, NodeStatus, ProjectMemoryState, RecentMemoryItemView, RecentMemorySnapshotView,
    RecentMemoryState, RecentMemoryStateView, RecentMemoryStatus, RecentNodeStatus,
    RecentNodeTodoView, RecentProjectView, RecentSessionReferenceView,
    RecentSnapshotPublicationKind, RecentTopicView, RecentTreeNodeView, SourceAvailability,
    TopicTree,
};
use chrono::TimeZone;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub(crate) struct ResolvedTimeRange {
    pub start: Option<chrono::DateTime<chrono::Utc>>,
    pub end: Option<chrono::DateTime<chrono::Utc>>,
    pub window_start: String,
    pub window_end: String,
    pub window_hours: i64,
}

fn parse_window_hours(raw: &str) -> AppResult<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(48);
    }
    if let Some(h_str) = trimmed.strip_suffix(['h', 'H']) {
        if let Ok(h) = h_str.trim().parse::<i64>() {
            if h > 0 {
                return Ok(h);
            }
        }
    } else if let Some(d_str) = trimmed.strip_suffix(['d', 'D']) {
        if let Ok(d) = d_str.trim().parse::<i64>() {
            if d > 0 {
                return Ok(d * 24);
            }
        }
    } else if let Ok(h) = trimmed.parse::<i64>() {
        if h > 0 {
            return Ok(h);
        }
    }
    Err(AppError::Validation(format!(
        "invalid time window '{}': expected e.g. 24h, 48h, 72h, 7d, 30d, or all",
        raw
    )))
}

fn parse_range_bound(raw: &str, is_end: bool) -> AppResult<chrono::DateTime<chrono::Utc>> {
    let trimmed = raw.trim();
    if let Ok(date) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let time = if is_end {
            chrono::NaiveTime::from_hms_nano_opt(23, 59, 59, 999_999_999)
                .expect("valid end-of-day time")
        } else {
            chrono::NaiveTime::from_hms_opt(0, 0, 0).expect("valid start-of-day time")
        };
        let naive_dt = date.and_time(time);
        let local_dt = chrono::Local
            .from_local_datetime(&naive_dt)
            .earliest()
            .or_else(|| chrono::Local.from_local_datetime(&naive_dt).latest())
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_else(|| chrono::DateTime::from_naive_utc_and_offset(naive_dt, chrono::Utc));
        return Ok(local_dt);
    }

    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Ok(dt.with_timezone(&chrono::Utc));
    }

    Err(AppError::Validation(format!(
        "invalid timestamp '{}': expected YYYY-MM-DD or RFC3339",
        raw
    )))
}

pub(crate) fn resolve_time_range(
    params: &MemoryRecentQueryParams,
    default_window_hours: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ResolvedTimeRange> {
    let is_all = params.all
        || params
            .window
            .as_deref()
            .map(|w| w.trim().eq_ignore_ascii_case("all"))
            .unwrap_or(false);

    if is_all {
        return Ok(ResolvedTimeRange {
            start: None,
            end: None,
            window_start: String::new(),
            window_end: now.to_rfc3339(),
            window_hours: 0,
        });
    }

    if params.since.is_some() || params.until.is_some() {
        let start = params
            .since
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| parse_range_bound(s, false))
            .transpose()?;
        let end = params
            .until
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| parse_range_bound(s, true))
            .transpose()?;

        if let (Some(s), Some(e)) = (start, end) {
            if s > e {
                return Err(AppError::Validation(
                    "since must not be after until".to_string(),
                ));
            }
        }

        let window_start = start.map(|d| d.to_rfc3339()).unwrap_or_default();
        let window_end = end.unwrap_or(now).to_rfc3339();
        let window_hours = match (start, end) {
            (Some(s), Some(e)) => (e - s).num_hours().max(1),
            (Some(s), None) => (now - s).num_hours().max(1),
            _ => 0,
        };

        return Ok(ResolvedTimeRange {
            start,
            end,
            window_start,
            window_end,
            window_hours,
        });
    }

    let hours = match params
        .window
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_window_hours(raw)?,
        None => default_window_hours.max(1),
    };
    let start_dt = now - chrono::Duration::hours(hours);
    Ok(ResolvedTimeRange {
        start: Some(start_dt),
        end: None,
        window_start: start_dt.to_rfc3339(),
        window_end: now.to_rfc3339(),
        window_hours: hours,
    })
}

fn parse_node_timestamp(node: &MemoryTreeNode) -> Option<chrono::DateTime<chrono::Utc>> {
    let ts_str = node
        .turn_started_at
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if !node.created_at.trim().is_empty() {
                &node.created_at
            } else {
                &node.updated_at
            }
        });

    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_str) {
        return Some(dt.with_timezone(&chrono::Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(ts_str, "%Y-%m-%d %H:%M:%S") {
        return Some(chrono::DateTime::from_naive_utc_and_offset(
            naive,
            chrono::Utc,
        ));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(ts_str, "%Y-%m-%d %H:%M") {
        return Some(chrono::DateTime::from_naive_utc_and_offset(
            naive,
            chrono::Utc,
        ));
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&node.created_at) {
        return Some(dt.with_timezone(&chrono::Utc));
    }
    None
}

fn node_in_range(node: &MemoryTreeNode, range: &ResolvedTimeRange) -> bool {
    if range.start.is_none() && range.end.is_none() {
        return true;
    }
    let Some(ts) = parse_node_timestamp(node) else {
        return false;
    };
    if let Some(s) = range.start {
        if ts < s {
            return false;
        }
    }
    if let Some(e) = range.end {
        if ts > e {
            return false;
        }
    }
    true
}

pub(crate) fn slice_projects_to_view_and_state(
    mut projects: Vec<ProjectMemoryState>,
    range: &ResolvedTimeRange,
) -> (RecentMemoryStateView, RecentMemoryState) {
    projects.sort_by(|a, b| a.project_slug.cmp(&b.project_slug));

    let mut recent_state = RecentMemoryState::new();
    recent_state.window_hours = (range.window_hours > 0).then_some(range.window_hours);

    let mut project_views = Vec::new();
    let mut latest_updated_at: Option<String> = None;

    for proj in projects {
        let mut topic_keys: Vec<String> = proj.topic_trees.keys().cloned().collect();
        topic_keys.sort();

        let mut filtered_trees: HashMap<String, TopicTree> = HashMap::new();
        let mut topic_views: Vec<RecentTopicView> = Vec::new();
        let mut items: Vec<RecentMemoryItemView> = Vec::new();
        let mut session_ids: HashSet<String> = HashSet::new();

        for t_key in topic_keys {
            let Some(tree) = proj.topic_trees.get(&t_key) else {
                continue;
            };

            let mut kept_nodes: Vec<&MemoryTreeNode> = Vec::new();
            kept_nodes.extend(
                tree.active_unexplored_nodes()
                    .into_iter()
                    .filter(|n| node_in_range(n, range)),
            );
            kept_nodes.extend(
                tree.completed_nodes()
                    .into_iter()
                    .filter(|n| node_in_range(n, range)),
            );

            if kept_nodes.is_empty() {
                continue;
            }

            let visible_ids: HashSet<String> = kept_nodes.iter().map(|n| n.id.clone()).collect();
            let mut state_nodes: HashMap<String, MemoryTreeNode> = HashMap::new();
            let mut node_views: Vec<RecentTreeNodeView> = Vec::with_capacity(kept_nodes.len());

            for node in kept_nodes {
                state_nodes.insert(node.id.clone(), node.clone());

                let status = match node.status {
                    NodeStatus::Completed => RecentNodeStatus::Completed,
                    NodeStatus::Continued => RecentNodeStatus::Continued,
                    NodeStatus::Unexplored => RecentNodeStatus::Unexplored,
                    NodeStatus::Dismissed => continue,
                };

                let recorded_at = node
                    .turn_started_at
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| Some(node.created_at.clone()));

                let parent_summary = node.parent_id.as_deref().and_then(|pid| {
                    if visible_ids.contains(pid) {
                        None
                    } else {
                        tree.nodes.get(pid).map(|p| p.summary.clone())
                    }
                });

                let short_id = node.short_id();
                if !short_id.is_empty() {
                    session_ids.insert(short_id.clone());
                }

                let occurred_at = recorded_at
                    .clone()
                    .unwrap_or_else(|| proj.updated_at.clone());
                items.push(RecentMemoryItemView {
                    item_id: format!("{}-{}", proj.project_slug, items.len() + 1),
                    revision_id: "rev-1".to_string(),
                    category: "recent_task".to_string(),
                    status: node.status.as_str().to_string(),
                    title: node.summary.clone(),
                    summary: node.summary.clone(),
                    rationale: String::new(),
                    occurred_at: occurred_at.clone(),
                    recommendation_rank: None,
                    source_availability: SourceAvailability::Available,
                    session_references: vec![RecentSessionReferenceView {
                        source_id: short_id,
                        session_id: node.source_session_id.clone(),
                        session_title: format!("会话 {}", node.short_id()),
                        source_agent: "agent".to_string(),
                        last_activity_at: occurred_at,
                        available: true,
                        unavailable_reason: None,
                    }],
                });

                node_views.push(RecentTreeNodeView {
                    id: node.id.clone(),
                    parent_id: node.parent_id.clone(),
                    status,
                    label: node.summary.clone(),
                    summary: node.summary.clone(),
                    recorded_at,
                    source_session_id: Some(node.source_session_id.clone()),
                    turn_index: Some(node.turn_index),
                    session_title: None,
                    source_agent: None,
                    session_available: None,
                    parent_summary,
                    kind: node.kind,
                    context: node.context.clone(),
                    detail: node.detail.clone(),
                    status_reason: node.status_reason.clone(),
                    resolved_by_session_id: node.resolved_by_session_id.clone(),
                    todo: node.todo.clone().map(RecentNodeTodoView::from),
                });
            }

            node_views.sort_by(|left, right| {
                let left_ts = left.recorded_at.as_deref().unwrap_or("");
                let right_ts = right.recorded_at.as_deref().unwrap_or("");
                right_ts.cmp(left_ts).then_with(|| left.id.cmp(&right.id))
            });

            topic_views.push(RecentTopicView {
                topic_id: tree.topic_id.clone(),
                topic: if tree.topic_name.is_empty() {
                    tree.topic_id.clone()
                } else {
                    tree.topic_name.clone()
                },
                description: tree.description.clone(),
                updated_at: proj.updated_at.clone(),
                nodes: node_views,
            });

            filtered_trees.insert(
                t_key,
                TopicTree {
                    topic_id: tree.topic_id.clone(),
                    topic_name: tree.topic_name.clone(),
                    description: tree.description.clone(),
                    root_node_ids: tree.root_node_ids.clone(),
                    nodes: state_nodes,
                },
            );
        }

        if topic_views.is_empty() {
            continue;
        }

        if latest_updated_at
            .as_deref()
            .map(|cur| proj.updated_at.as_str() > cur)
            .unwrap_or(true)
        {
            latest_updated_at = Some(proj.updated_at.clone());
        }

        project_views.push(RecentProjectView {
            project_key: proj.project_slug.clone(),
            project_title: proj.project_slug.clone(),
            project_path: None,
            summary: format!("{} topics", topic_views.len()),
            no_material_change: false,
            latest_activity_at: proj.updated_at.clone(),
            source_session_count: session_ids.len() as i64,
            items,
            topics: topic_views,
        });

        recent_state.projects.insert(
            proj.project_slug.clone(),
            ProjectMemoryState {
                project_slug: proj.project_slug,
                topic_trees: filtered_trees,
                session_watermarks: proj.session_watermarks,
                updated_at: proj.updated_at,
            },
        );
    }

    if project_views.is_empty() {
        return (
            RecentMemoryStateView {
                status: RecentMemoryStatus::Empty,
                snapshot: None,
                latest_attempt_task_id: None,
                latest_attempt_error: None,
                last_sync: None,
            },
            recent_state,
        );
    }

    let target_watermark = latest_updated_at.unwrap_or_else(|| range.window_end.clone());
    let view = RecentMemoryStateView {
        status: RecentMemoryStatus::Ready,
        snapshot: Some(RecentMemorySnapshotView {
            snapshot_id: "recent-state-snapshot".to_string(),
            sequence: 1,
            target_watermark: target_watermark.clone(),
            window_start: range.window_start.clone(),
            window_end: range.window_end.clone(),
            window_hours: range.window_hours,
            publication_kind: RecentSnapshotPublicationKind::Generated,
            reused_from_snapshot_id: None,
            content_generated_at: target_watermark.clone(),
            published_at: range.window_end.clone(),
            projects: project_views,
        }),
        latest_attempt_task_id: None,
        latest_attempt_error: None,
        last_sync: None,
    };

    (view, recent_state)
}
