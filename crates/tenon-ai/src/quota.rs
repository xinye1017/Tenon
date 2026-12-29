//! Only account meters are exposed. Session/context usage is a separate counter.
use serde::Serialize;
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Quota {
    pub label: String,
    pub remaining: u8,
    pub resets_at: Option<i64>,
}

impl Quota {
    pub fn new(label: &str, used_percent: f64, resets_at: Option<i64>) -> Self {
        Self {
            label: label.chars().filter(|c| !c.is_control()).take(48).collect(),
            remaining: (100.0 - used_percent).clamp(0.0, 100.0).round() as u8,
            resets_at,
        }
    }
}

pub fn timestamp(s: &str) -> Option<i64> {
    Some(OffsetDateTime::parse(s, &Rfc3339).ok()?.unix_timestamp())
}

// ACP quota/status is optional. An empty snapshot also clears old meters.
pub(crate) fn acp(snapshot: &Value) -> Vec<Quota> {
    snapshot["pools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["meters"].as_array())
        .flatten()
        .filter_map(|m| {
            let used = m["usedPercent"].as_f64().or_else(|| {
                let limit = m["limit"].as_f64().filter(|l| *l > 0.0)?;
                let used = m["used"]
                    .as_f64()
                    .or_else(|| m["remaining"].as_f64().map(|n| limit - n))?;
                Some(100.0 * used / limit)
            })?;
            let label = m["label"]
                .as_str()
                .or_else(|| m["meterId"].as_str())
                .unwrap_or("账户");
            Some(Quota::new(
                label,
                used,
                m["resetsAt"].as_str().and_then(timestamp),
            ))
        })
        .take(24)
        .collect()
}

pub(crate) fn codex(limits: &Value) -> Vec<Quota> {
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            let window = &limits[key];
            let label = match window["windowDurationMins"].as_u64() {
                Some(10080) => "每周".to_owned(),
                Some(n) if n % 60 == 0 => format!("{} 小时", n / 60),
                Some(n) => format!("{n} 分钟"),
                None => if key == "primary" {
                    "主要额度"
                } else {
                    "次要额度"
                }
                .to_owned(),
            };
            Some(Quota::new(
                &label,
                window["usedPercent"].as_f64()?,
                window["resetsAt"].as_i64(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accounts_are_not_context_windows() {
        assert!(acp(&json!({"used": 4, "size": 10})).is_empty());
        let meters = acp(&json!({"pools":[{"meters":[
            {"meterId":"weekly","usedPercent":87.5,"resetsAt":"1970-01-01T08:00:42+08:00"},
            {"remaining":17,"limit":50},{"limit":0,"used":30}
        ]}]}));
        assert_eq!(meters.len(), 2);
        assert_eq!(meters[0].resets_at, Some(42));
        assert_eq!(meters[0].remaining, 13);
        assert_eq!(meters[1].remaining, 34);
        let limits =
            codex(&json!({"primary":{"usedPercent":110,"windowDurationMins":300,"resetsAt":42}}));
        assert_eq!(limits, vec![Quota::new("5 小时", 100.0, Some(42))]);
    }
}
