//! 年度报告海报导出（对齐 cc-switch 年度报告 PosterPanel 的导出能力）：
//! 生成自包含 SVG 海报（墨金配色），可保存到文件或用浏览器/预览打开。

use std::path::{Path, PathBuf};

use crate::annual::AnnualReport;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// 千分位整数格式化。
fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// 渲染年度报告 SVG 海报（900×1200，墨金深色主题）。
pub fn render_annual_poster_svg(report: &AnnualReport) -> String {
    let gold = "#c9a25f";
    let gold_dim = "#8a6b35";
    let text = "#f0e6d2";
    let text_dim = "#b8a98c";
    let faint = "#8a7c63";
    let bg = "#0f0d0a";
    let bg1 = "#17130d";
    let panel = "#201a11";
    let stroke = "rgba(219,181,121,0.22)";

    let top_model = report
        .top_model
        .as_ref()
        .map(|(m, n)| format!("{m} · {} 次", fmt_int(*n)))
        .unwrap_or_else(|| "—".into());
    let top_tool = report
        .top_tool
        .as_ref()
        .map(|(m, n)| format!("{m} · {} 次", fmt_int(*n)))
        .unwrap_or_else(|| "—".into());
    let peak_day = report
        .peak_day
        .as_ref()
        .map(|(d, n)| format!("{d} · {} 次", fmt_int(*n)))
        .unwrap_or_else(|| "—".into());
    let pct = |n: u64| {
        if report.total_requests > 0 {
            format!("{}%", n * 100 / report.total_requests)
        } else {
            "0%".into()
        }
    };

    let max_month = report
        .months
        .iter()
        .map(|m| m.tokens)
        .max()
        .unwrap_or(0)
        .max(1);
    // 12 个月柱状图：x 起点 70，宽度 760，每柱 44，间距 20。
    let mut bars = String::new();
    for (i, m) in report.months.iter().enumerate() {
        let h = ((m.tokens as f64 / max_month as f64) * 140.0).max(2.0);
        let x = 70 + i * 64;
        let y = 770.0 - h;
        bars.push_str(&format!(
            r#"<rect x="{x}" y="{y:.1}" width="44" height="{h:.1}" rx="4" fill="{gold}" opacity="0.75"/><text x="{}" y="792" font-size="11" fill="{faint}" text-anchor="middle">{}</text>"#,
            x + 22,
            m.month
        ));
    }

    let mut stats = String::new();
    let cards: [(&str, String); 6] = [
        ("总请求", fmt_int(report.total_requests)),
        ("总 Token", fmt_int(report.total_tokens)),
        ("输入 Token", fmt_int(report.input_tokens)),
        ("输出 Token", fmt_int(report.output_tokens)),
        ("活跃天数", format!("{} 天", report.active_days)),
        ("最长连续", format!("{} 天", report.longest_streak)),
    ];
    for (i, (label, value)) in cards.iter().enumerate() {
        let col = i % 3;
        let row = i / 3;
        let x = 70 + col * 260;
        let y = 260 + row * 100;
        stats.push_str(&format!(
            r#"<rect x="{x}" y="{y}" width="240" height="84" rx="12" fill="{panel}" stroke="{stroke}"/><text x="{}" y="{}" font-size="13" fill="{faint}">{}</text><text x="{}" y="{}" font-size="24" font-weight="600" fill="{text}">{}</text>"#,
            x + 18,
            y + 32,
            esc(label),
            x + 18,
            y + 68,
            esc(value)
        ));
    }

    let mut details = String::new();
    let rows: [(&str, String); 6] = [
        ("最常用模型", top_model),
        ("最常用工具", top_tool),
        ("单日峰值", peak_day),
        ("使用模型数", format!("{}", report.used_models)),
        ("使用工具数", format!("{}", report.used_tools)),
        ("缓存读取 Token", fmt_int(report.cache_read_tokens)),
    ];
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = 860 + i * 34;
        details.push_str(&format!(
            r#"<text x="70" y="{y}" font-size="14" fill="{faint}">{}</text><text x="830" y="{y}" font-size="14" fill="{text}" text-anchor="end">{}</text>"#,
            esc(label),
            esc(value)
        ));
    }

    let mut badges = String::new();
    for (i, b) in report.badges.iter().take(8).enumerate() {
        let col = i % 4;
        let row = i / 4;
        let x = 70 + col * 195;
        let y = 1080 + row * 46;
        badges.push_str(&format!(
            r#"<rect x="{x}" y="{y}" width="180" height="36" rx="18" fill="{gold}" opacity="0.16"/><text x="{}" y="{}" font-size="13" fill="{gold}" text-anchor="middle">{}</text>"#,
            x + 90,
            y + 23,
            esc(b.label)
        ));
    }

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="900" height="1200" viewBox="0 0 900 1200">
<defs>
<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="{bg1}"/>
<stop offset="1" stop-color="{bg}"/>
</linearGradient>
</defs>
<rect width="900" height="1200" fill="url(#bg)"/>
<text x="70" y="100" font-size="44" font-weight="700" fill="{gold}" letter-spacing="6">{year} 年度用量报告</text>
<text x="70" y="140" font-size="16" fill="{text_dim}">ns-switch · 商量切换器</text>
<line x1="70" y1="165" x2="830" y2="165" stroke="{gold_dim}" stroke-width="1"/>
{stats}
<text x="70" y="540" font-size="18" font-weight="600" fill="{text}">每月 Token 用量</text>
{bars}
<text x="70" y="840" font-size="18" font-weight="600" fill="{text}">关键洞察</text>
{details}
<text x="70" y="1060" font-size="18" font-weight="600" fill="{text}">年度徽章（{badge_count}）</text>
{badges}
<text x="70" y="1170" font-size="12" fill="{faint}">时段分布：夜间 {night} · 清晨 {morning} · 周末 {weekend}</text>
</svg>
"##,
        year = report.year,
        stats = stats,
        bars = bars,
        details = details,
        badges = badges,
        badge_count = report.badges.len(),
        night = pct(report.night_requests),
        morning = pct(report.morning_requests),
        weekend = pct(report.weekend_requests),
    )
}

/// 导出年度海报到目录（文件名 `ns-switch-annual-<year>.svg`）。
pub fn export_annual_poster(report: &AnnualReport, dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {e}"))?;
    let path = dir.join(format!("ns-switch-annual-{}.svg", report.year));
    std::fs::write(&path, render_annual_poster_svg(report))
        .map_err(|e| format!("写入海报失败: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annual::{build_annual_report, AnnualBadge};

    fn sample() -> AnnualReport {
        let mut r = build_annual_report(
            2026,
            &[crate::session::RequestDetail {
                ts_ms: 1_780_000_000_000,
                tool: "claude".into(),
                model: "claude-sonnet-4".into(),
                input_tokens: 1000,
                output_tokens: 500,
            }],
            200,
        );
        r.badges.push(AnnualBadge {
            id: "test",
            label: "A&B <徽章>",
            desc: String::new(),
        });
        r
    }

    #[test]
    fn poster_svg_contains_report_fields_and_escapes() {
        let report = sample();
        let svg = render_annual_poster_svg(&report);
        assert!(svg.starts_with("<svg"));
        assert!(svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains("2026 年度用量报告"));
        assert!(svg.contains("1,500"), "总 token 千分位");
        assert!(svg.contains("A&amp;B &lt;徽章&gt;"), "徽章文本需 XML 转义");
        // 12 个月份柱子
        assert_eq!(svg.matches("<rect x=\"").count() >= 12, true);
        assert!(svg.contains("claude-sonnet-4"));
    }

    #[test]
    fn export_annual_poster_writes_file() {
        let dir = std::env::temp_dir().join(format!(
            "ns-annual-poster-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let report = sample();
        let path = export_annual_poster(&report, &dir).unwrap();
        assert!(path.ends_with("ns-switch-annual-2026.svg"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("<svg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
