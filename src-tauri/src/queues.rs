//! Download queues. Every queue has its own ordered list of downloads, how many
//! of them run at once, an optional schedule (start time, stop time, weekdays)
//! and an action to run when all of its downloads have finished.

use crate::{platform, state::AppState, util::{self, unix_now}};
use chrono::{Datelike, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, path::Path};
use tauri::{Emitter, State};

pub const QUEUES_FILE: &str = "queues.json";
pub const MAIN_QUEUE: &str = "main";
const MAX_QUEUES: usize = 30;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Queue {
    pub id: String,
    pub name: String,
    /// Downloads in the order they will be started.
    pub gids: Vec<String>,
    /// How many of this queue's downloads run at the same time.
    pub concurrent: u8,
    pub schedule_enabled: bool,
    pub start_at_unix: u64,
    /// 0 = no stop time.
    pub stop_at_unix: u64,
    /// 0 = Sunday … 6 = Saturday. Empty = once.
    pub repeat_days: Vec<u8>,
    /// none, quit, sleep, hibernate, shutdown
    pub after_complete: String,
    /// idle, armed, running, power_pending
    pub state: String,
    pub power_at_unix: u64,
    pub message: String,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            id: MAIN_QUEUE.into(), name: "Main queue".into(), gids: Vec::new(), concurrent: 3,
            schedule_enabled: false, start_at_unix: 0, stop_at_unix: 0, repeat_days: Vec::new(),
            after_complete: "none".into(), state: "idle".into(), power_at_unix: 0, message: String::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueUpdate {
    pub id: String,
    pub name: String,
    pub concurrent: u8,
    pub schedule_enabled: bool,
    #[serde(default)]
    pub start_at_unix: u64,
    #[serde(default)]
    pub stop_at_unix: u64,
    #[serde(default)]
    pub repeat_days: Vec<u8>,
    pub after_complete: String,
}

pub fn validate_schedule(start: u64, stop: u64, days: &[u8], now: u64) -> Result<(), String> {
    if start == 0 { return Err("Choose a start time".into()); }
    if days.is_empty() && (start <= now || start > now + 366 * 86_400) { return Err("Choose a future start time within one year, or pick days to repeat on".into()); }
    if stop != 0 && stop <= start && days.is_empty() { return Err("The stop time must be after the start time".into()); }
    if days.len() > 7 || days.iter().any(|day| *day > 6) { return Err("Invalid repeat days".into()); }
    Ok(())
}

/// How long a scheduled run lasts. A stop time of day before the start time
/// (start 23:00, stop 06:00) means the next morning.
fn run_length(start: u64, stop: u64) -> u64 {
    if stop > start { stop - start } else { 86_400 - (start - stop) % 86_400 }
}

/// Next time after `after` whose weekday is in `days`, at `start`'s local time of day.
pub fn next_occurrence(start: u64, days: &[u8], after: u64) -> Option<u64> {
    let time: NaiveTime = Local.timestamp_opt(start as i64, 0).single()?.time();
    let after_local = Local.timestamp_opt(after as i64, 0).single()?;
    for offset in 0..=7 {
        let date = after_local.date_naive() + chrono::Days::new(offset);
        if !days.contains(&(date.weekday().num_days_from_sunday() as u8)) { continue; }
        let unix = Local.from_local_datetime(&date.and_time(time)).earliest()?.timestamp() as u64;
        if unix > after { return Some(unix); }
    }
    None
}

/// Same duration between start and stop on every repetition.
fn stop_for(queue: &Queue, start: u64) -> u64 {
    if queue.stop_at_unix == 0 { return 0; }
    let duration = queue.stop_at_unix.saturating_sub(queue.start_at_unix);
    if duration == 0 { 0 } else { start + duration }
}

fn when(unix: u64) -> String {
    Local.timestamp_opt(unix as i64, 0).single().map(|time| time.format("%a %d %b, %H:%M").to_string()).unwrap_or_default()
}

/// Idle or waiting for the next scheduled start, depending on the schedule.
fn settle(queue: &mut Queue, now: u64, message: &str) {
    queue.power_at_unix = 0;
    if queue.schedule_enabled {
        if queue.start_at_unix > now {
            queue.state = "armed".into();
            queue.message = format!("{message}Starts {}.", when(queue.start_at_unix)).trim().to_string();
            return;
        }
        if let Some(next) = (!queue.repeat_days.is_empty()).then(|| next_occurrence(queue.start_at_unix, &queue.repeat_days, now)).flatten() {
            queue.stop_at_unix = stop_for(queue, next);
            queue.start_at_unix = next;
            queue.state = "armed".into();
            queue.message = format!("{message}Next start {}.", when(next)).trim().to_string();
            return;
        }
        queue.schedule_enabled = false;
    }
    queue.state = "idle".into();
    queue.message = message.trim().to_string();
}

pub fn load(data_dir: &Path, now: u64) -> Result<Vec<Queue>, String> {
    let mut queues: Vec<Queue> = util::load_json(&data_dir.join(QUEUES_FILE))?.unwrap_or_default();
    if !queues.iter().any(|queue| queue.id == MAIN_QUEUE) { queues.insert(0, Queue::default()); }
    for queue in &mut queues { recover_after_restart(queue, now); }
    Ok(queues)
}

/// Running queues keep running after a restart; a pending power action never
/// survives one, and a one-time start that was missed is dropped.
pub fn recover_after_restart(queue: &mut Queue, now: u64) {
    match queue.state.as_str() {
        "running" => {}
        "power_pending" => settle(queue, now, "Namao was restarted, so the finish action was cancelled. "),
        "armed" if queue.start_at_unix <= now => settle(queue, now, "The scheduled start was missed while Namao was closed. "),
        "armed" => {}
        _ => { queue.state = "idle".into(); }
    }
}

#[allow(clippy::ptr_arg)]
fn persist(state: &AppState, queues: &Vec<Queue>) -> Result<(), String> {
    util::save_json(&state.data_dir.join(QUEUES_FILE), queues)?;
    let _ = state.app.emit("queues-changed", queues);
    Ok(())
}

/// Change the queues under the lock, then save and broadcast them.
fn update<R>(state: &AppState, change: impl FnOnce(&mut Vec<Queue>) -> Result<R, String>) -> Result<R, String> {
    let mut queues = state.queues.lock().map_err(|e| e.to_string())?;
    let result = change(&mut queues)?;
    persist(state, &queues)?;
    Ok(result)
}

fn find<'a>(queues: &'a mut [Queue], id: &str) -> Result<&'a mut Queue, String> {
    queues.iter_mut().find(|queue| queue.id == id).ok_or_else(|| "That queue no longer exists".to_string())
}

/// Downloads the user paused. A running queue must not start these again.
pub fn hold(state: &AppState, gids: impl IntoIterator<Item = String>) {
    if let Ok(mut held) = state.held.lock() { held.extend(gids); }
}

/// Let queues start these downloads again.
pub fn release<'a>(state: &AppState, gids: impl IntoIterator<Item = &'a String>) {
    if let Ok(mut held) = state.held.lock() { for gid in gids { held.remove(gid); } }
}

/// Whether the download is in a queue that is running now.
pub fn is_running(state: &AppState, gid: &str) -> bool {
    state.queues.lock().is_ok_and(|queues| queues.iter().any(|queue| queue.state == "running" && queue.gids.iter().any(|member| member == gid)))
}

/// Downloads in running queues that are not the user's own pauses.
pub fn not_started(state: &AppState) -> Vec<String> {
    let members: Vec<String> = state.queues.lock().map(|queues| queues.iter().filter(|queue| queue.state == "running")
        .flat_map(|queue| queue.gids.iter().cloned()).collect()).unwrap_or_default();
    let held = state.held.lock().map(|held| held.clone()).unwrap_or_default();
    members.into_iter().filter(|gid| !held.contains(gid)).collect()
}

fn take_over(queues: &mut [Queue], old: &str, new: &[String]) -> bool {
    let mut changed = false;
    for queue in queues.iter_mut() {
        if let Some(index) = queue.gids.iter().position(|gid| gid == old) {
            queue.gids.splice(index..=index, new.iter().cloned());
            changed = true;
        }
    }
    changed
}

/// A retry, or the files behind a magnet link, get a new id. They take the
/// place of the old one, so the download stays in its queue.
pub fn replace_member(state: &AppState, old: &str, new: &[String]) {
    let Ok(mut queues) = state.queues.lock() else { return };
    if take_over(&mut queues, old, new) {
        if let Err(error) = persist(state, &queues) { eprintln!("Queue save failed: {error}"); }
    }
}

fn statuses(state: &AppState) -> BTreeMap<String, String> {
    let Ok(entries) = state.downloads.lock() else { return BTreeMap::new() };
    let failing = state.failing.lock().map(|failing| failing.clone()).unwrap_or_default();
    entries.iter().map(|(gid, item)| {
        let status = if item.waits_for_internet() { HELD }
            // It may still be retried or paused, so it has not failed yet.
            else if item.status == "error" && failing.contains(gid) { "recovering" }
            else { item.status.as_str() };
        (gid.clone(), status.to_string())
    }).collect()
}

async fn pause_members(state: &AppState, gids: &[String]) {
    let statuses = statuses(state);
    // Stopped with their queue: they no longer start when the internet is back.
    if let Ok(mut entries) = state.downloads.lock() {
        for gid in gids { if let Some(entry) = entries.get_mut(gid) { entry.offline = false; } }
    }
    for gid in gids {
        let running = matches!(statuses.get(gid).map(String::as_str), Some("active" | "waiting"));
        if running && state.engine.rpc("forcePause", vec![json!(gid)]).await.is_ok() {
            if let Ok(mut entries) = state.downloads.lock() {
                if let Some(entry) = entries.get_mut(gid) { entry.status = "paused".into(); entry.download_speed = 0; entry.connections = 0; }
            }
        }
    }
    state.notify_downloads_changed();
}

/// Put downloads into a queue (taking them out of any other queue).
pub fn assign(state: &AppState, id: &str, gids: &[String]) -> Result<Vec<Queue>, String> {
    update(state, |queues| {
        find(queues, id)?;
        for queue in queues.iter_mut() { queue.gids.retain(|gid| !gids.contains(gid)); }
        let target = find(queues, id)?;
        for gid in gids { if !target.gids.contains(gid) { target.gids.push(gid.clone()); } }
        Ok(queues.clone())
    })
}

#[tauri::command]
pub fn list_queues(state: State<'_, AppState>) -> Result<Vec<Queue>, String> {
    Ok(state.queues.lock().map_err(|e| e.to_string())?.clone())
}

#[tauri::command]
pub fn create_queue(state: State<'_, AppState>, name: String) -> Result<Queue, String> {
    let name = util::clean_text(name.trim(), 40);
    if name.is_empty() { return Err("Give the queue a name".into()); }
    update(&state, |queues| {
        if queues.len() >= MAX_QUEUES { return Err(format!("You can have up to {MAX_QUEUES} queues")); }
        if queues.iter().any(|queue| queue.name.eq_ignore_ascii_case(&name)) { return Err("A queue with this name already exists".into()); }
        let queue = Queue { id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(), name, ..Default::default() };
        queues.push(queue.clone());
        Ok(queue)
    })
}

#[tauri::command]
pub async fn update_queue(state: State<'_, AppState>, request: QueueUpdate) -> Result<Queue, String> {
    let now = unix_now();
    if !(1..=20).contains(&request.concurrent) { return Err("Files at the same time must be 1–20".into()); }
    if !platform::POWER_ACTIONS.contains(&request.after_complete.as_str()) { return Err("Invalid action after the queue finishes".into()); }
    let name = util::clean_text(request.name.trim(), 40);
    if name.is_empty() { return Err("Give the queue a name".into()); }
    let mut days = request.repeat_days.clone();
    days.sort_unstable();
    days.dedup();
    if request.schedule_enabled { validate_schedule(request.start_at_unix, request.stop_at_unix, &days, now)?; }
    let (queue, pause) = update(&state, |queues| {
        if queues.iter().any(|queue| queue.id != request.id && queue.name.eq_ignore_ascii_case(&name)) { return Err("A queue with this name already exists".into()); }
        let queue = find(queues, &request.id)?;
        queue.name = name.clone();
        queue.concurrent = request.concurrent;
        queue.after_complete = request.after_complete.clone();
        queue.schedule_enabled = request.schedule_enabled;
        queue.repeat_days = days.clone();
        let mut pause = false;
        if request.schedule_enabled {
            let start = if request.start_at_unix > now { request.start_at_unix }
                else { next_occurrence(request.start_at_unix, &days, now).ok_or("Could not work out the next start time")? };
            queue.stop_at_unix = if request.stop_at_unix == 0 { 0 } else { start + run_length(request.start_at_unix, request.stop_at_unix) };
            queue.start_at_unix = start;
            if queue.state != "running" {
                queue.state = "armed".into();
                queue.message = format!("Starts {}.", when(start));
                pause = true;
            }
        } else {
            queue.start_at_unix = 0;
            queue.stop_at_unix = 0;
            if queue.state == "armed" { queue.state = "idle".into(); queue.message.clear(); }
        }
        Ok((queue.clone(), pause))
    })?;
    // Scheduled downloads wait for their start time.
    if pause { pause_members(&state, &queue.gids).await; }
    Ok(queue)
}

#[tauri::command]
pub fn delete_queue(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if id == MAIN_QUEUE { return Err("The main queue can't be deleted".into()); }
    update(&state, |queues| {
        let before = queues.len();
        queues.retain(|queue| queue.id != id);
        if queues.len() == before { return Err("That queue no longer exists".into()); }
        Ok(())
    })
}

#[tauri::command]
pub async fn add_to_queue(state: State<'_, AppState>, id: String, gids: Vec<String>) -> Result<Vec<Queue>, String> {
    if gids.is_empty() || gids.len() > 5000 { return Err("Choose 1–5000 downloads".into()); }
    let known = statuses(&state);
    let gids: Vec<String> = gids.into_iter().filter(|gid| known.get(gid).is_some_and(|status| status != "complete")).collect();
    if gids.is_empty() { return Err("Finished downloads can't be queued. Use Download again first.".into()); }
    let queues = assign(&state, &id, &gids)?;
    // Joining a queue that waits for its schedule pauses the download until then.
    if queues.iter().any(|queue| queue.id == id && queue.state == "armed") { pause_members(&state, &gids).await; }
    Ok(queues)
}

#[tauri::command]
pub fn remove_from_queue(state: State<'_, AppState>, gids: Vec<String>) -> Result<Vec<Queue>, String> {
    update(&state, |queues| {
        for queue in queues.iter_mut() { queue.gids.retain(|gid| !gids.contains(gid)); }
        Ok(queues.clone())
    })
}

#[tauri::command]
pub fn move_in_queue(state: State<'_, AppState>, id: String, gid: String, direction: String) -> Result<Vec<Queue>, String> {
    update(&state, |queues| {
        let queue = find(queues, &id)?;
        let index = queue.gids.iter().position(|item| *item == gid).ok_or("That download is not in this queue")?;
        let item = queue.gids.remove(index);
        let target = match direction.as_str() {
            "top" => 0,
            "bottom" => queue.gids.len(),
            "up" => index.saturating_sub(1),
            "down" => (index + 1).min(queue.gids.len()),
            _ => { queue.gids.insert(index, item); return Err("Unknown direction".into()); }
        };
        queue.gids.insert(target, item);
        Ok(queues.clone())
    })
}

#[tauri::command]
pub fn start_queue(state: State<'_, AppState>, id: String) -> Result<Vec<Queue>, String> {
    let started = update(&state, |queues| {
        let queue = find(queues, &id)?;
        if queue.gids.is_empty() { return Err("This queue is empty. Add downloads to it first.".into()); }
        release(&state, &queue.gids);
        queue.state = "running".into();
        queue.power_at_unix = 0;
        queue.message = "Running.".into();
        Ok(queues.clone())
    })?;
    // Started by the user, so mobile data is fine.
    if let (Some(queue), Ok(mut entries)) = (started.iter().find(|queue| queue.id == id), state.downloads.lock()) {
        for gid in &queue.gids { if let Some(entry) = entries.get_mut(gid) { entry.offline = false; } }
    }
    Ok(started)
}

#[tauri::command]
pub async fn stop_queue(state: State<'_, AppState>, id: String) -> Result<Vec<Queue>, String> {
    let gids = update(&state, |queues| {
        let now = unix_now();
        let queue = find(queues, &id)?;
        settle(queue, now, "Stopped. ");
        Ok(queue.gids.clone())
    })?;
    pause_members(&state, &gids).await;
    Ok(state.queues.lock().map_err(|e| e.to_string())?.clone())
}

async fn engine_idle(state: &AppState) -> Result<bool, String> {
    let active = state.engine.rpc("tellActive", vec![json!(["gid"])]).await?;
    if active.as_array().is_none_or(|list| !list.is_empty()) { return Ok(false); }
    let waiting = state.engine.rpc("tellWaiting", vec![json!(0), json!(1000), json!(["status"])]).await?;
    Ok(waiting.as_array().is_some_and(|list| list.iter().all(|entry| entry.get("status").and_then(Value::as_str) == Some("paused"))))
}

const HELD: &str = "held";

/// What a running queue should do next, given its members' statuses.
#[derive(Debug, PartialEq)]
pub enum Step { Start(Vec<String>), Wait, Finished { failed: usize } }

pub fn plan(queue: &Queue, statuses: &BTreeMap<String, String>) -> Step {
    let members: Vec<(&String, &str)> = queue.gids.iter().filter_map(|gid| statuses.get(gid).map(|status| (gid, status.as_str()))).collect();
    let running = members.iter().filter(|(_, status)| matches!(*status, "active" | "waiting" | "recovering" | "moving")).count();
    let pending: Vec<String> = members.iter().filter(|(_, status)| *status == "paused").map(|(gid, _)| (*gid).clone()).collect();
    // Paused by the user: the queue is not finished, but waits for them.
    if running == 0 && pending.is_empty() && members.iter().any(|(_, status)| *status == HELD) { return Step::Wait; }
    if running == 0 && pending.is_empty() {
        let failed = members.iter().filter(|(_, status)| matches!(*status, "error" | "removed" | "interrupted")).count();
        return Step::Finished { failed };
    }
    let slots = (queue.concurrent as usize).saturating_sub(running);
    if slots == 0 || pending.is_empty() { Step::Wait } else { Step::Start(pending.into_iter().take(slots).collect()) }
}

/// Called every couple of seconds. `startup` is true once, after the first
/// engine sync, to hold back downloads that belong to queues that aren't running.
pub async fn tick(state: &AppState, startup: bool) {
    let now = unix_now();
    // The queues come first: whatever is in them by now is also in the list of downloads.
    let Ok(snapshot) = state.queues.lock().map(|queues| queues.clone()) else { return };
    let mut statuses = statuses(state);
    if let Ok(mut held) = state.held.lock() {
        held.retain(|gid| statuses.contains_key(gid));
        for gid in held.iter() {
            if let Some(status) = statuses.get_mut(gid).filter(|status| *status == "paused") { *status = HELD.into(); }
        }
    }

    // Finished and deleted downloads leave their queue.
    let stale: BTreeSet<&String> = snapshot.iter().flat_map(|queue| &queue.gids)
        .filter(|gid| statuses.get(*gid).is_none_or(|status| status == "complete")).collect();
    if !stale.is_empty() {
        let _ = update(state, |queues| {
            for queue in queues.iter_mut() { queue.gids.retain(|gid| !stale.contains(gid)); }
            Ok(())
        });
    }

    for queue in snapshot {
        match queue.state.as_str() {
            "armed" if startup => pause_members(state, &queue.gids).await,
            "idle" if startup => pause_members(state, &queue.gids).await,
            // On mobile data it starts once there is Wi-Fi.
            "armed" if queue.schedule_enabled && now >= queue.start_at_unix && !crate::connection::is_metered() => {
                let _ = update(state, |queues| {
                    let queue = find(queues, &queue.id)?;
                    queue.state = "running".into();
                    queue.message = "Started on schedule.".into();
                    release(state, &queue.gids);
                    Ok(())
                });
            }
            "running" => {
                if queue.schedule_enabled && queue.stop_at_unix != 0 && now >= queue.stop_at_unix {
                    pause_members(state, &queue.gids).await;
                    let _ = update(state, |queues| { settle(find(queues, &queue.id)?, now, "Paused at the scheduled stop time. "); Ok(()) });
                    continue;
                }
                match plan(&queue, &statuses) {
                    Step::Wait => {}
                    // Nothing can start now; they would only fail.
                    Step::Start(_) if crate::connection::is_out() => {}
                    Step::Start(gids) => {
                        for gid in gids {
                            if state.engine.rpc("unpause", vec![json!(gid)]).await.is_ok() {
                                if let Ok(mut entries) = state.downloads.lock() {
                                    if let Some(entry) = entries.get_mut(&gid) { entry.status = "waiting".into(); }
                                }
                            }
                        }
                        state.notify_downloads_changed();
                    }
                    Step::Finished { failed } => {
                        let action = queue.after_complete.clone();
                        let _ = update(state, |queues| {
                            let queue = find(queues, &queue.id)?;
                            if failed > 0 || action == "none" {
                                let message = if failed > 0 { format!("Finished, but {failed} download(s) failed. ") } else { "All downloads finished. ".into() };
                                settle(queue, now, &message);
                            } else {
                                queue.state = "power_pending".into();
                                queue.power_at_unix = now + 60;
                                queue.message = format!("All downloads finished. {} in 60 seconds. Stop the queue to cancel.", match action.as_str() {
                                    "shutdown" => "Shutting down", "sleep" => "Going to sleep", "hibernate" => "Hibernating", _ => "Quitting Namao" });
                            }
                            Ok(())
                        });
                    }
                }
            }
            "power_pending" if now >= queue.power_at_unix => {
                // Never cut off other running downloads.
                if crate::connection::waiting(state) > 0 { continue; }
                if !matches!(engine_idle(state).await, Ok(true)) { continue; }
                let action = queue.after_complete.clone();
                let _ = update(state, |queues| { settle(find(queues, &queue.id)?, now, &format!("Finished and ran \"{action}\". ")); Ok(()) });
                if action == "quit" { state.request_exit(); }
                else if let Err(error) = platform::power_action(&action) { eprintln!("{error}"); }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statuses(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(gid, status)| (gid.to_string(), status.to_string())).collect()
    }

    #[test]
    fn a_queue_leaves_downloads_the_user_paused_alone() {
        let queue = Queue { gids: vec!["a".into(), "b".into()], concurrent: 1, ..Default::default() };
        assert_eq!(plan(&queue, &statuses(&[("a", HELD), ("b", "paused")])), Step::Start(vec!["b".into()]));
        assert_eq!(plan(&queue, &statuses(&[("a", HELD), ("b", "active")])), Step::Wait);
        // Not finished either, or it could shut the computer down.
        assert_eq!(plan(&queue, &statuses(&[("a", HELD), ("b", "complete")])), Step::Wait);
    }

    #[test]
    fn a_download_with_a_new_id_keeps_its_place() {
        let mut queues = vec![Queue { gids: vec!["a".into(), "b".into(), "c".into()], ..Default::default() }];
        assert!(take_over(&mut queues, "b", &["x".into(), "y".into()]));
        assert_eq!(queues[0].gids, ["a", "x", "y", "c"]);
        assert!(!take_over(&mut queues, "b", &["z".into()]));
    }

    #[test]
    fn overnight_runs_end_the_next_morning() {
        assert_eq!(run_length(1_000, 4_600), 3_600);
        assert_eq!(run_length(23 * 3600, 6 * 3600), 7 * 3600);
    }

    #[test]
    fn schedules_are_validated() {
        let now = 1_700_000_000;
        assert!(validate_schedule(now + 120, 0, &[], now).is_ok());
        assert!(validate_schedule(now - 60, 0, &[], now).is_err());
        assert!(validate_schedule(now - 60, 0, &[1, 2], now).is_ok());
        assert!(validate_schedule(now + 120, now + 60, &[], now).is_err());
        assert!(validate_schedule(now + 120, 0, &[9], now).is_err());
        assert!(validate_schedule(0, 0, &[1], now).is_err());
    }

    #[test]
    fn repeating_schedules_find_the_next_weekday() {
        let start = Local.with_ymd_and_hms(2026, 1, 5, 2, 30, 0).unwrap().timestamp() as u64; // Monday
        let after = start + 60;
        let next = next_occurrence(start, &(0..7).collect::<Vec<_>>(), after).unwrap();
        assert_eq!(Local.timestamp_opt(next as i64, 0).unwrap().format("%H:%M").to_string(), "02:30");
        let wednesday = next_occurrence(start, &[3], after).unwrap();
        assert_eq!(Local.timestamp_opt(wednesday as i64, 0).unwrap().weekday(), chrono::Weekday::Wed);
    }

    #[test]
    fn running_queue_fills_free_slots_in_order() {
        let queue = Queue { gids: vec!["a".into(), "b".into(), "c".into(), "d".into()], concurrent: 2, ..Default::default() };
        assert_eq!(plan(&queue, &statuses(&[("a", "active"), ("b", "paused"), ("c", "paused"), ("d", "paused")])), Step::Start(vec!["b".into()]));
        assert_eq!(plan(&queue, &statuses(&[("a", "active"), ("b", "waiting"), ("c", "paused")])), Step::Wait);
        assert_eq!(plan(&queue, &statuses(&[("a", "paused"), ("b", "paused"), ("c", "paused")])), Step::Start(vec!["a".into(), "b".into()]));
        assert_eq!(plan(&queue, &statuses(&[("a", "complete"), ("b", "error")])), Step::Finished { failed: 1 });
        // A file still on its way to its folder must not be cut off by a shutdown.
        assert_eq!(plan(&queue, &statuses(&[("a", "complete"), ("b", "moving")])), Step::Wait);
        assert_eq!(plan(&queue, &statuses(&[])), Step::Finished { failed: 0 });
    }

    #[test]
    fn restart_drops_power_actions_and_missed_one_time_starts() {
        let now = 1_700_000_000;
        let mut pending = Queue { state: "power_pending".into(), power_at_unix: now + 5, after_complete: "shutdown".into(), ..Default::default() };
        recover_after_restart(&mut pending, now);
        assert_eq!(pending.state, "idle");
        assert_eq!(pending.power_at_unix, 0);
        let mut future = Queue { state: "armed".into(), schedule_enabled: true, start_at_unix: now + 600, ..Default::default() };
        recover_after_restart(&mut future, now);
        assert_eq!(future.state, "armed");
        let mut missed = Queue { state: "armed".into(), schedule_enabled: true, start_at_unix: now - 600, ..Default::default() };
        recover_after_restart(&mut missed, now);
        assert_eq!(missed.state, "idle");
        let mut weekly = Queue { state: "armed".into(), schedule_enabled: true, start_at_unix: now - 600, repeat_days: (0..7).collect(), ..Default::default() };
        recover_after_restart(&mut weekly, now);
        assert_eq!(weekly.state, "armed");
        assert!(weekly.start_at_unix > now);
        let mut running = Queue { state: "running".into(), ..Default::default() };
        recover_after_restart(&mut running, now);
        assert_eq!(running.state, "running");
    }
}
