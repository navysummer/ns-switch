//! 供应商维度代理请求统计 —— 对齐 cc-switch `usage/ProviderStatsTable`。

use crate::xlsx::ProxyLogRow;
use std::collections::{BTreeMap, BTreeSet};

/// 按供应商聚合的一行统计。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderStatRow {
    pub provider: String,
    pub requests: u64,
    pub success: u64,
    pub failed: u64,
    pub avg_elapsed_ms: u64,
    pub models: usize,
    pub tools: usize,
}

impl ProviderStatRow {
    /// 成功率（0–100）。
    pub fn success_rate(&self) -> f64 {
        if self.requests == 0 {
            0.0
        } else {
            self.success as f64 / self.requests as f64 * 100.0
        }
    }
}

/// 聚合代理请求日志为供应商统计（按请求数降序、供应商名升序；空供应商记为「（未知）」）。
pub fn aggregate_provider_stats(rows: &[ProxyLogRow]) -> Vec<ProviderStatRow> {
    struct Acc {
        requests: u64,
        success: u64,
        failed: u64,
        elapsed_sum: u64,
        models: BTreeSet<String>,
        tools: BTreeSet<String>,
    }
    let mut map: BTreeMap<String, Acc> = BTreeMap::new();
    for r in rows {
        let key = if r.provider.trim().is_empty() {
            "（未知）".to_string()
        } else {
            r.provider.trim().to_string()
        };
        let acc = map.entry(key).or_insert_with(|| Acc {
            requests: 0,
            success: 0,
            failed: 0,
            elapsed_sum: 0,
            models: BTreeSet::new(),
            tools: BTreeSet::new(),
        });
        acc.requests += 1;
        if (200..300).contains(&r.status) {
            acc.success += 1;
        } else {
            acc.failed += 1;
        }
        acc.elapsed_sum += r.elapsed_ms;
        if !r.actual_model.trim().is_empty() {
            acc.models.insert(r.actual_model.clone());
        }
        if !r.tool.trim().is_empty() {
            acc.tools.insert(r.tool.clone());
        }
    }
    let mut out: Vec<ProviderStatRow> = map
        .into_iter()
        .map(|(provider, a)| ProviderStatRow {
            provider,
            requests: a.requests,
            success: a.success,
            failed: a.failed,
            avg_elapsed_ms: if a.requests > 0 {
                a.elapsed_sum / a.requests
            } else {
                0
            },
            models: a.models.len(),
            tools: a.tools.len(),
        })
        .collect();
    out.sort_by(|a, b| b.requests.cmp(&a.requests).then(a.provider.cmp(&b.provider)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(provider: &str, tool: &str, model: &str, status: u16, elapsed_ms: u64) -> ProxyLogRow {
        ProxyLogRow {
            ts_ms: 0,
            tool: tool.into(),
            provider: provider.into(),
            requested_model: model.into(),
            actual_model: model.into(),
            status,
            elapsed_ms,
        }
    }

    #[test]
    fn aggregates_by_provider() {
        let rows = vec![
            row("OpenRouter", "claude", "m1", 200, 100),
            row("OpenRouter", "claude", "m2", 200, 300),
            row("OpenRouter", "codex", "m1", 500, 200),
            row("88API", "claude", "m3", 200, 50),
            row("", "gemini", "m4", 200, 10),
        ];
        let stats = aggregate_provider_stats(&rows);
        assert_eq!(stats.len(), 3);
        let or = &stats[0];
        assert_eq!(or.provider, "OpenRouter");
        assert_eq!(or.requests, 3);
        assert_eq!(or.success, 2);
        assert_eq!(or.failed, 1);
        assert_eq!(or.avg_elapsed_ms, 200);
        assert_eq!(or.models, 2);
        assert_eq!(or.tools, 2);
        assert!((or.success_rate() - 66.6666).abs() < 0.01);
        // 按请求数降序：OpenRouter(3) → 88API(1) → （未知）(1)，同请求数按名称排序。
        assert_eq!(stats[1].provider, "88API");
        assert_eq!(stats[2].provider, "（未知）");
        assert_eq!(stats[2].success_rate(), 100.0);
        assert!(aggregate_provider_stats(&[]).is_empty());
    }
}
