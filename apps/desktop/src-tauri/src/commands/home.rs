//! Read-only local usage. Neither account identifiers nor individual requests cross IPC.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
    sync::Mutex,
    time::SystemTime,
};
use tauri::State;
use tenon_ai::quota::{Quota, timestamp};
use tenon_core::organize::{Judgment, Judgments, Store};

use crate::state::SharedState;

#[derive(Clone, Default, Serialize, Debug, PartialEq)]
pub struct Day {
    tokens: u64,
    cache: u64,
    calls: u64,
}

#[derive(Serialize)]
pub struct Activity {
    days: Option<Vec<Day>>,
    quotas: BTreeMap<String, Vec<Quota>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Row {
    t: String,
    source: String,
    rejected: bool,
    handed_on: bool,
    #[serde(rename = "in")]
    input: u64,
    out: u64,
    cache_read: u64,
    cache_write: u64,
}

// The webview supplies local midnights, including the final exclusive boundary.
// Using fixed 24-hour buckets would miscount DST transitions.
fn aggregate(reader: impl BufRead, midnights: &[i64]) -> std::io::Result<Vec<Day>> {
    let mut days = vec![Day::default(); midnights.len() - 1];
    for line in reader.split(b'\n') {
        let Ok(r) = serde_json::from_slice::<Row>(&line?) else {
            continue;
        };
        if r.rejected || matches!(r.source.as_str(), "probe" | "mcp" | "search") {
            continue;
        }
        let Some(t) = timestamp(&r.t) else { continue };
        let Some(i) = midnights
            .partition_point(|&start| start <= t)
            .checked_sub(1)
        else {
            continue;
        };
        let Some(d) = days.get_mut(i) else { continue };
        for n in [r.input, r.out, r.cache_read, r.cache_write] {
            d.tokens = d.tokens.saturating_add(n);
        }
        d.cache = d.cache.saturating_add(r.cache_read);
        d.calls += u64::from(!r.handed_on);
    }
    Ok(days)
}

struct Rollup {
    modified: SystemTime,
    size: u64,
    midnights: Vec<i64>,
    days: Vec<Day>,
}

static LEDGER: Mutex<Option<Rollup>> = Mutex::new(None);

fn usage(dir: &Path, midnights: Vec<i64>) -> Option<Vec<Day>> {
    let file = File::open(dir.join("usage.jsonl")).ok()?;
    let meta = file.metadata().ok()?;
    let modified = meta.modified().ok()?;
    let size = meta.len();
    let mut cache = LEDGER.lock().ok()?;
    if let Some(old) = cache.as_ref()
        && old.modified == modified
        && old.size == size
        && old.midnights == midnights
    {
        return Some(old.days.clone());
    }
    let days = aggregate(BufReader::new(file), &midnights).ok()?;
    *cache = Some(Rollup {
        modified,
        size,
        midnights,
        days: days.clone(),
    });
    Some(days)
}

fn local_quotas(dir: &Path) -> BTreeMap<String, Vec<Quota>> {
    let mut result = BTreeMap::new();
    let Some(data) = File::open(dir.join("quotas.json"))
        .ok()
        .and_then(|f| serde_json::from_reader::<_, serde_json::Map<_, _>>(BufReader::new(f)).ok())
    else {
        return result;
    };
    for entry in data.values() {
        let q = &entry["quota"];
        let agent = match q["provider"].as_str() {
            Some("codex") => "Codex",
            Some("claude" | "claude-code") => "Claude",
            Some("gemini") => "Gemini",
            Some("copilot") => "Copilot",
            Some("trae") => "Trae",
            _ => continue,
        };
        let Some(windows) = q["windows"].as_array() else {
            continue;
        };
        for w in windows {
            if w["text"] == true || w["aside"] == true || w["balance"] == true {
                continue;
            }
            let (Some(used), Some(reset)) = (
                w["used"].as_f64(),
                w["resetsAt"].as_str().and_then(timestamp),
            ) else {
                continue;
            };
            let label = w["name"].as_str().unwrap_or("账户");
            result
                .entry(agent.to_owned())
                .or_insert_with(Vec::new)
                .push(Quota::new(label, used, Some(reset)));
        }
    }
    result
}

#[tauri::command]
pub async fn home_activity(midnights: Vec<i64>) -> Result<Activity, String> {
    if !(2..=372).contains(&midnights.len()) || midnights.windows(2).any(|w| w[0] >= w[1]) {
        return Err("日期区间无效".into());
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| env::home_dir().map(|dir| dir.join(".config")))
        .ok_or("找不到本机配置目录")?;
    tauri::async_runtime::spawn_blocking(move || {
        let dir = base.join("magpie");
        Activity {
            days: usage(&dir, midnights),
            quotas: local_quotas(&dir),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

// Use the organizer's last index. Visiting Home must not trigger a vault scan.
#[tauri::command]
pub async fn home_pending(state: State<'_, SharedState>) -> Result<Option<usize>, String> {
    let store = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let Some(ws) = guard.workspace.as_ref() else {
            return Ok(None);
        };
        Store::new(&guard.data_dir, ws)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let scope = store.scope().ok()?;
        if !scope.is_ready() {
            return None;
        }
        let records = store.records().ok()?;
        let policy = store.policy().ok()?;
        let index = store.index();
        let mut judgments = Judgments::default();
        judgments.refresh(&index, policy.rules.current(), &scope);
        Some(
            index
                .notes
                .keys()
                .filter(|path| {
                    scope.allows(path)
                        && records.outcome(path).is_none()
                        && !matches!(judgments.get(path), Judgment::Suggest { .. })
                })
                .count(),
        )
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_midnight_merges_agents_and_filters_probes_and_retries() {
        let rows = br#"{"agent":"codex","t":"1970-01-01T23:59:59+01:00","in":4,"cache_read":2}
{"agent":"claude","t":"1970-01-01T22:59:59Z","out":10,"cache_write":1}
{"t":"1970-01-01T22:59:59Z","handed_on":true,"in":3}
{"t":"1970-01-01T23:00:00Z","in":1}
{"t":"1970-01-01T23:00:00Z","rejected":true,"in":100}
{"t":"1970-01-01T23:00:00Z","source":"probe","in":100}
{"t":"1970-01-02T23:00:00Z","in":12}
{"in":"#;
        assert_eq!(
            aggregate(&rows[..], &[0, 82800, 169200]).unwrap(),
            vec![
                Day {
                    tokens: 20,
                    cache: 2,
                    calls: 2
                },
                Day {
                    tokens: 1,
                    cache: 0,
                    calls: 1
                }
            ]
        );
    }

    #[test]
    fn only_explicit_account_meters_cross_the_bridge() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("quotas.json"), r#"{
            "a":{"quota":{"provider":"codex","user":"private","windows":[
                {"name":"weekly","used":25,"resetsAt":"1970-01-01T00:00:42Z"},
                {"name":"text","used":0,"text":true,"resetsAt":"1970-01-01T00:00:42Z"}
            ]}},
            "b":{"quota":{"provider":"private","windows":[{"name":"hidden","used":0,"resetsAt":"1970-01-01T00:00:42Z"}]}}
        }"#).unwrap();
        let quotas = local_quotas(dir.path());
        assert_eq!(quotas.len(), 1);
        assert_eq!(quotas["Codex"], vec![Quota::new("weekly", 25.0, Some(42))]);
        assert!(usage(dir.path(), vec![0, 1]).is_none());
    }
}
