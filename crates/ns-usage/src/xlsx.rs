//! 用量导出 XLSX（最小 Open XML 工作簿：`zip` + 手写 OOXML，对齐 cc-switch `usage_export` 多工作表）。
//!
//! 工作表：请求明细 / 模型统计 / 每日趋势。纯字符串用 `inlineStr`（免共享字符串表），
//! 数值写 `<v>`。单表最多 1,048,575 条数据行（Excel 上限）。

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::session::{DailyCount, ModelStats, RequestDetail};

/// Excel 单工作表最大数据行数（含表头共 1,048,576 行）。
const MAX_DATA_ROWS: usize = 1_048_575;

enum Cell {
    Text(String),
    Num(u64),
    /// 表头文本（加粗样式 `s="1"`）。
    Header(String),
    /// 金额（4 位小数数字格式，样式 `s="2"`）。
    Money(f64),
    /// 日期时间（Excel 序列值 + 自定义格式 `yyyy-mm-dd hh:mm:ss`，样式 `s="3"`）。
    DateTime(u64),
}

impl Cell {
    fn text(s: impl Into<String>) -> Self {
        Cell::Text(s.into())
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\r' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// 列号（0 基）→ Excel 列字母（0→A，26→AA）。
/// Unix 毫秒 → Excel 1900 日期系统序列值（1899-12-30 为 0，含小数时间）。
fn excel_serial(ts_ms: u64) -> f64 {
    (ts_ms as f64) / 86_400_000.0 + 25_569.0
}

fn col_name(mut col: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    name.iter().rev().collect()
}

fn sheet_xml(rows: &[Vec<Cell>], widths: &[f32]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    );
    // 冻结首行（schema 顺序：sheetViews → cols → sheetData → autoFilter）
    xml.push_str(
        "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>",
    );
    if !widths.is_empty() {
        xml.push_str("<cols>");
        for (i, w) in widths.iter().enumerate() {
            let n = i + 1;
            xml.push_str(&format!(
                "<col min=\"{n}\" max=\"{n}\" width=\"{w}\" customWidth=\"1\"/>"
            ));
        }
        xml.push_str("</cols>");
    }
    xml.push_str("<sheetData>");
    for (r, row) in rows.iter().enumerate() {
        let row_num = r + 1;
        xml.push_str(&format!("<row r=\"{row_num}\">"));
        for (c, cell) in row.iter().enumerate() {
            let addr = format!("{}{}", col_name(c), row_num);
            match cell {
                Cell::Text(t) => {
                    xml.push_str(&format!(
                        "<c r=\"{addr}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                        xml_escape(t)
                    ));
                }
                Cell::Num(n) => {
                    xml.push_str(&format!("<c r=\"{addr}\"><v>{n}</v></c>"));
                }
                Cell::Header(t) => {
                    xml.push_str(&format!(
                        "<c r=\"{addr}\" s=\"1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                        xml_escape(t)
                    ));
                }
                Cell::Money(v) => {
                    let v = if v.is_finite() { *v } else { 0.0 };
                    xml.push_str(&format!(
                        "<c r=\"{addr}\" s=\"2\"><v>{v:.6}</v></c>"
                    ));
                }
                Cell::DateTime(ts_ms) => {
                    let serial = excel_serial(*ts_ms);
                    xml.push_str(&format!(
                        "<c r=\"{addr}\" s=\"3\"><v>{serial:.8}</v></c>"
                    ));
                }
            }
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData>");
    // 自动筛选（表头行为第 1 行；schema 顺序在 sheetData 之后）
    if let Some(first) = rows.first() {
        if !first.is_empty() {
            xml.push_str(&format!(
                "<autoFilter ref=\"A1:{}{}\"/>",
                col_name(first.len() - 1),
                1
            ));
        }
    }
    xml.push_str("</worksheet>");
    xml
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="2"><numFmt numFmtId="164" formatCode="0.0000"/><numFmt numFmtId="165" formatCode="yyyy-mm-dd hh:mm:ss"/></numFmts>
<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="1"><fill><patternFill patternType="none"/></fill></fills>
<borders count="1"><border/></borders>
<cellStyleXfs count="1"><xf/></cellStyleXfs>
<cellXfs count="4"><xf xfId="0"/><xf xfId="0" fontId="1" applyFont="1"/><xf xfId="0" numFmtId="164" applyNumberFormat="1"/><xf xfId="0" numFmtId="165" applyNumberFormat="1"/></cellXfs>
</styleSheet>"#;

/// 代理请求日志行（供应商维度；来自本地路由 `RequestLog`）。
#[derive(Debug, Clone)]
pub struct ProxyLogRow {
    pub ts_ms: u64,
    pub tool: String,
    pub provider: String,
    pub requested_model: String,
    pub actual_model: String,
    pub status: u16,
    pub elapsed_ms: u64,
}

/// 构建用量导出工作簿字节（XLSX）。
pub fn usage_workbook(
    details: &[RequestDetail],
    stats: &[ModelStats],
    daily: &[DailyCount],
) -> Vec<u8> {
    usage_workbook_with_proxy(details, stats, daily, &[])
}

/// 同 `usage_workbook`，额外带「代理请求日志 / 供应商统计」两张表（供应商维度）。
pub fn usage_workbook_with_proxy(
    details: &[RequestDetail],
    stats: &[ModelStats],
    daily: &[DailyCount],
    proxy_log: &[ProxyLogRow],
) -> Vec<u8> {
    // 请求明细
    let mut detail_rows: Vec<Vec<Cell>> = Vec::with_capacity(details.len().min(MAX_DATA_ROWS) + 1);
    detail_rows.push(vec![
        Cell::Header("时间".into()),
        Cell::Header("工具".into()),
        Cell::Header("模型".into()),
        Cell::Header("输入token".into()),
        Cell::Header("输出token".into()),
    ]);
    for d in details.iter().take(MAX_DATA_ROWS) {
        detail_rows.push(vec![
            Cell::DateTime(d.ts_ms),
            Cell::text(d.tool.clone()),
            Cell::text(d.model.clone()),
            Cell::Num(d.input_tokens),
            Cell::Num(d.output_tokens),
        ]);
    }
    // 模型统计
    let mut stat_rows: Vec<Vec<Cell>> = vec![vec![
        Cell::Header("模型".into()),
        Cell::Header("请求数".into()),
        Cell::Header("输入token".into()),
        Cell::Header("输出token".into()),
        Cell::Header("缓存读token".into()),
        Cell::Header("花费USD".into()),
    ]];
    for s in stats.iter().take(MAX_DATA_ROWS) {
        stat_rows.push(vec![
            Cell::text(s.model.clone()),
            Cell::Num(s.requests),
            Cell::Num(s.input_tokens),
            Cell::Num(s.output_tokens),
            Cell::Num(s.cache_read_tokens),
            match s.cost_usd {
                Some(c) => Cell::Money(c),
                None => Cell::text(""),
            },
        ]);
    }
    // 每日趋势
    let mut daily_rows: Vec<Vec<Cell>> = vec![vec![
        Cell::Header("日期".into()),
        Cell::Header("请求数".into()),
        Cell::Header("输入token".into()),
        Cell::Header("输出token".into()),
    ]];
    for d in daily.iter().take(MAX_DATA_ROWS) {
        daily_rows.push(vec![
            Cell::text(d.date.clone()),
            Cell::Num(d.requests),
            Cell::Num(d.input_tokens),
            Cell::Num(d.output_tokens),
        ]);
    }

    // 工具统计（按明细来源聚合：请求数 / 输入 / 输出）
    let mut tool_map: std::collections::BTreeMap<String, (u64, u64, u64)> =
        std::collections::BTreeMap::new();
    for d in details {
        let e = tool_map
            .entry(d.tool.clone())
            .or_insert((0, 0, 0));
        e.0 += 1;
        e.1 += d.input_tokens;
        e.2 += d.output_tokens;
    }
    let mut tool_vec: Vec<(String, (u64, u64, u64))> = tool_map.into_iter().collect();
    tool_vec.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(&b.0)));
    let mut tool_rows: Vec<Vec<Cell>> = vec![vec![
        Cell::Header("工具".into()),
        Cell::Header("请求数".into()),
        Cell::Header("输入token".into()),
        Cell::Header("输出token".into()),
    ]];
    for (tool, (requests, input, output)) in tool_vec {
        tool_rows.push(vec![
            Cell::text(tool),
            Cell::Num(requests),
            Cell::Num(input),
            Cell::Num(output),
        ]);
    }

    // 列宽（与各表列语义对应：时间/名称/数字）
    let mut sheets: Vec<(&str, Vec<Vec<Cell>>, &[f32])> = vec![
        ("请求明细", detail_rows, &[20.0, 10.0, 26.0, 12.0, 12.0]),
        ("模型统计", stat_rows, &[28.0, 10.0, 12.0, 12.0, 14.0, 12.0]),
        ("每日趋势", daily_rows, &[12.0, 10.0, 12.0, 12.0]),
        ("工具统计", tool_rows, &[12.0, 10.0, 12.0, 12.0]),
    ];
    // 供应商维度（代理请求日志非空时追加两张表）。
    if !proxy_log.is_empty() {
        let mut pl_rows: Vec<Vec<Cell>> =
            Vec::with_capacity(proxy_log.len().min(MAX_DATA_ROWS) + 1);
        pl_rows.push(vec![
            Cell::Header("时间".into()),
            Cell::Header("工具".into()),
            Cell::Header("供应商".into()),
            Cell::Header("请求模型".into()),
            Cell::Header("实际模型".into()),
            Cell::Header("状态".into()),
            Cell::Header("耗时ms".into()),
        ]);
        for r in proxy_log.iter().take(MAX_DATA_ROWS) {
            pl_rows.push(vec![
                Cell::DateTime(r.ts_ms),
                Cell::text(r.tool.clone()),
                Cell::text(r.provider.clone()),
                Cell::text(r.requested_model.clone()),
                Cell::text(r.actual_model.clone()),
                Cell::Num(r.status as u64),
                Cell::Num(r.elapsed_ms),
            ]);
        }
        // 供应商统计：请求数 / 成功数 / 平均耗时ms。
        let mut pv: std::collections::BTreeMap<String, (u64, u64, u64)> =
            std::collections::BTreeMap::new();
        for r in proxy_log {
            let key = if r.provider.is_empty() {
                "（未知）".to_string()
            } else {
                r.provider.clone()
            };
            let e = pv.entry(key).or_insert((0, 0, 0));
            e.0 += 1;
            if (200..300).contains(&r.status) {
                e.1 += 1;
            }
            e.2 += r.elapsed_ms;
        }
        let mut pv_vec: Vec<(String, (u64, u64, u64))> = pv.into_iter().collect();
        pv_vec.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(&b.0)));
        let mut pv_rows: Vec<Vec<Cell>> = vec![vec![
            Cell::Header("供应商".into()),
            Cell::Header("请求数".into()),
            Cell::Header("成功数".into()),
            Cell::Header("平均耗时ms".into()),
        ]];
        for (name, (requests, ok, total_ms)) in pv_vec {
            let avg = if requests > 0 { total_ms / requests } else { 0 };
            pv_rows.push(vec![
                Cell::text(name),
                Cell::Num(requests),
                Cell::Num(ok),
                Cell::Num(avg),
            ]);
        }
        sheets.push(("代理请求日志", pl_rows, &[20.0, 10.0, 24.0, 26.0, 26.0, 8.0, 10.0]));
        sheets.push(("供应商统计", pv_rows, &[24.0, 10.0, 10.0, 12.0]));
    }
    build_xlsx(&sheets)
}

fn build_xlsx(sheets: &[(&str, Vec<Vec<Cell>>, &[f32])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(&mut buf);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // [Content_Types].xml（动态补 sheet Override）
    let mut ct = CONTENT_TYPES.to_string();
    let mut overrides = String::new();
    for (i, _) in sheets.iter().enumerate() {
        overrides.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>",
            i + 1
        ));
    }
    ct = ct.replace("</Types>", &format!("{overrides}</Types>"));
    let _ = zip.start_file("[Content_Types].xml", opts);
    let _ = zip.write_all(ct.as_bytes());
    let _ = zip.start_file("_rels/.rels", opts);
    let _ = zip.write_all(ROOT_RELS.as_bytes());

    // workbook.xml + rels
    let mut wb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>",
    );
    let mut wb_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (i, (name, _, _)) in sheets.iter().enumerate() {
        let rid = i + 1;
        wb.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{rid}\" r:id=\"rId{rid}\"/>",
            xml_escape(name)
        ));
        wb_rels.push_str(&format!(
            "<Relationship Id=\"rId{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{rid}.xml\"/>"
        ));
    }
    wb.push_str("</sheets></workbook>");
    let styles_rid = sheets.len() + 1;
    wb_rels.push_str(&format!(
        "<Relationship Id=\"rId{styles_rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>"
    ));
    wb_rels.push_str("</Relationships>");

    let _ = zip.start_file("xl/workbook.xml", opts);
    let _ = zip.write_all(wb.as_bytes());
    let _ = zip.start_file("xl/_rels/workbook.xml.rels", opts);
    let _ = zip.write_all(wb_rels.as_bytes());
    let _ = zip.start_file("xl/styles.xml", opts);
    let _ = zip.write_all(STYLES.as_bytes());

    for (i, (_, rows, widths)) in sheets.iter().enumerate() {
        let _ = zip.start_file(format!("xl/worksheets/sheet{}.xml", i + 1), opts);
        let _ = zip.write_all(sheet_xml(rows, widths).as_bytes());
    }
    let _ = zip.finish();
    buf.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbook_with_proxy_log_adds_provider_sheets() {
        let proxy = vec![
            ProxyLogRow {
                ts_ms: 1_700_000_000_000,
                tool: "claude".into(),
                provider: "88api".into(),
                requested_model: "claude-sonnet-4-5".into(),
                actual_model: "claude-sonnet-4-5".into(),
                status: 200,
                elapsed_ms: 120,
            },
            ProxyLogRow {
                ts_ms: 1_700_000_001_000,
                tool: "claude".into(),
                provider: "88api".into(),
                requested_model: "claude-opus-4-1".into(),
                actual_model: "claude-opus-4-1".into(),
                status: 500,
                elapsed_ms: 80,
            },
            ProxyLogRow {
                ts_ms: 1_700_000_002_000,
                tool: "codex".into(),
                provider: "openrouter".into(),
                requested_model: "gpt-5".into(),
                actual_model: "gpt-5".into(),
                status: 200,
                elapsed_ms: 40,
            },
        ];
        let bytes = usage_workbook_with_proxy(&[], &[], &[], &proxy);
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        let names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
            .collect();
        assert!(names.contains(&"xl/worksheets/sheet5.xml".to_string()));
        assert!(names.contains(&"xl/worksheets/sheet6.xml".to_string()));
        let mut wb = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/workbook.xml").unwrap(),
            &mut wb,
        )
        .unwrap();
        assert!(wb.contains("代理请求日志"), "{wb}");
        assert!(wb.contains("供应商统计"), "{wb}");
        let mut s5 = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet5.xml").unwrap(),
            &mut s5,
        )
        .unwrap();
        assert!(s5.contains("供应商") && s5.contains("88api") && s5.contains("openrouter"));
        let mut s6 = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet6.xml").unwrap(),
            &mut s6,
        )
        .unwrap();
        // 88api：2 请求、1 成功、平均耗时 100ms
        assert!(s6.contains("88api") && s6.contains(">2<") && s6.contains(">100<"), "{s6}");
    }

    #[test]
    fn col_names() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(27), "AB");
    }

    #[test]
    fn xml_escape_specials() {
        assert_eq!(xml_escape("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
    }

    #[test]
    fn workbook_is_valid_zip_with_three_sheets() {
        let details = vec![RequestDetail {
            ts_ms: 1_700_000_000_000,
            tool: "claude".into(),
            model: "claude-sonnet-4-5".into(),
            input_tokens: 1200,
            output_tokens: 300,
        }];
        let stats = vec![ModelStats {
            model: "claude-sonnet-4-5".into(),
            requests: 1,
            input_tokens: 1200,
            output_tokens: 300,
            cache_read_tokens: 500,
            cost_usd: Some(0.0123),
        }];
        let daily = vec![DailyCount {
            date: "2026-01-02".into(),
            requests: 1,
            input_tokens: 1200,
            output_tokens: 300,
        }];
        let bytes = usage_workbook(&details, &stats, &daily);
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        let names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
            .collect();
        assert!(names.contains(&"[Content_Types].xml".to_string()));
        assert!(names.contains(&"xl/workbook.xml".to_string()));
        assert!(names.contains(&"xl/worksheets/sheet1.xml".to_string()));
        assert!(names.contains(&"xl/worksheets/sheet2.xml".to_string()));
        assert!(names.contains(&"xl/worksheets/sheet3.xml".to_string()));
        assert!(names.contains(&"xl/worksheets/sheet4.xml".to_string()));
        let mut wb = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/workbook.xml").unwrap(),
            &mut wb,
        )
        .unwrap();
        assert!(wb.contains("请求明细"));
        assert!(wb.contains("模型统计"));
        assert!(wb.contains("每日趋势"));
        assert!(wb.contains("工具统计"));
        let mut s1 = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut s1,
        )
        .unwrap();
        assert!(s1.contains("claude-sonnet-4-5"));
        assert!(s1.contains("<v>1200</v>"));
        // 表头加粗样式 + 列宽 + 冻结首行 + 自动筛选
        assert!(s1.contains("s=\"1\""));
        assert!(s1.contains("<cols><col min=\"1\" max=\"1\" width=\"20\""));
        assert!(s1.contains("state=\"frozen\""));
        assert!(s1.contains("<autoFilter ref=\"A1:E1\"/>"));
        // 工具统计表：按来源工具聚合
        let mut s4 = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet4.xml").unwrap(),
            &mut s4,
        )
        .unwrap();
        assert!(s4.contains("claude"));
        assert!(s4.contains("<v>1200</v>"));
        // 样式表含加粗字体
        let mut styles = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/styles.xml").unwrap(),
            &mut styles,
        )
        .unwrap();
        assert!(styles.contains("<b/>"));
        assert!(styles.contains("fontId=\"1\""));
        assert!(styles.contains("<numFmt numFmtId=\"164\" formatCode=\"0.0000\"/>"));
        assert!(styles.contains("<numFmt numFmtId=\"165\" formatCode=\"yyyy-mm-dd hh:mm:ss\"/>"));
        // 请求明细：时间为日期类型（s="3"，Excel 序列值）
        assert!(s1.contains("s=\"3\""));
        // 2023-11-14T22:13:20Z → Excel 序列约 45244.9259
        assert!(s1.contains("<v>45244.92"), "serial: {}", &s1[..s1.len().min(400)]);
        // 模型统计表：花费列为金额格式（s="2"）
        let mut s2 = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet2.xml").unwrap(),
            &mut s2,
        )
        .unwrap();
        assert!(s2.contains("s=\"2\""));
    }
}
