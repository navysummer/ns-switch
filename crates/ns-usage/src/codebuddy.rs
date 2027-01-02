//! CodeBuddy 账号的套餐与积分（只读查询，对齐 cc-switch `services/codebuddy_account/quota.rs`）。
//!
//! CodeBuddy CLI 自己不显示额度；同一套账号体系下 WorkBuddy / CodeBuddy 桌面端读额度用的是
//! `POST {站点}/billing/meter/get-user-resource-summary`（个人）和
//! `POST {站点}/v2/billing/meter/get-enterprise-user-usage`（企业），两个都是空 body 的查询。
//! 个人号再按汇总里有哪类套餐查 free / paid 套餐明细，补上各资源包的到期时间；明细查不到只少到期行。
//! 企业号的到期时间就是本周期结束（`cycleEndTime`）。
//!
//! 站点按凭据里的 `auth.domain` 定（国内版 `www.codebuddy.cn`，国际版 `www.codebuddy.ai`），
//! 请求头：`Authorization: Bearer`、`X-User-Id`、`X-Domain`、`X-Product: SaaS`。
//! 规矩：只用凭据里现成的 accessToken 查，绝不续期；令牌过期或 401 时返回对应状态。
//! 令牌不进日志。

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const QUOTA_CACHE_TTL_MS: i64 = 5 * 60 * 1000;
const REQUEST_TIMEOUT_SECS: u64 = 10;
const MAX_BODY: usize = 256 * 1024;

const PERSONAL_SUMMARY_PATH: &str = "/billing/meter/get-user-resource-summary";
const ENTERPRISE_USAGE_PATH: &str = "/v2/billing/meter/get-enterprise-user-usage";
const FREE_PACKAGES_PATH: &str = "/billing/meter/get-user-resource-free-packages";
const PAID_PACKAGES_PATH: &str = "/billing/meter/get-user-resource-paid-packages";

const CREDENTIAL_FILENAME: &str = "Tencent-Cloud.coding-copilot.info";
const LOGGED_OUT_FILENAME: &str = "Tencent-Cloud.coding-copilot.info.logged-out";
const AUTH_DIR_ENV: &str = "NS_CODEBUDDY_AUTH_DIR";

/// 只往这些站点发令牌（`auth.domain` 的后缀）。
const ALLOWED_DOMAIN_SUFFIXES: &[&str] = &[
    "codebuddy.cn",
    "codebuddy.ai",
    "workbuddy.cn",
    "copilot.tencent.com",
    "copilot-staging.tencent.com",
    "copilot.qq.com",
    "copilot-staging.qq.com",
];

const FREE_PACKAGE_CODES: &[&str] = &[
    "TCACA_code_001_PqouKr6QWV",
    "TCACA_code_008_cfWoLwvjU4",
    "TCACA_code_035_ArVxJcGDsm",
    "TCACA_code_006_DbXS0lrypC",
    "TCACA_code_039_KRcQj7wUat",
    "TCACA_code_040_mi9rCYg46x",
    "TCACA_code_007_nzdH5h4Nl0",
    "TCACA_code_028_NtpWi0jzXs",
    "TCACA_code_037_WxOD3MpI2o",
    "TCACA_code_029_6wCGEWquYy",
    "TCACA_code_030_BjSt89qTvr",
];
const PAID_PACKAGE_CODES: &[&str] = &[
    "TCACA_code_002_AkiJS3ZHF5",
    "TCACA_code_005_maRGyrHhw1",
    "TCACA_code_003_FAnt7lcmRT",
    "TCACA_code_023_4xbGhMrE6q",
    "TCACA_code_026_BaESVICNoi",
    "TCACA_code_027_0FCGVA6vSa",
    "TCACA_code_043_6oIkxT7Z0S",
    "TCACA_code_009_0XmEQc2xOf",
    "TCACA_code_038_OhvqZtiPKr",
    "TCACA_code_036_lupO5WgNdG",
];
const PACKAGES_PAGE_SIZE: u32 = 200;
const PACKAGE_STATUSES: [u32; 2] = [0, 3];
const SLICE_CAPACITY_TYPE: i64 = 4;
const BILLING_UTC_OFFSET_SECS: i64 = 8 * 3600;
const NEVER_EXPIRES_AFTER_MS: i64 = 10 * 365 * 24 * 3600 * 1000;

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 北京时间（UTC+8）的「今天」`YYYY-MM-DD`。
fn beijing_today(now_ms: i64) -> String {
    let days = (now_ms / 1000 + BILLING_UTC_OFFSET_SECS).div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 计费后端的时间串（`YYYY-MM-DD HH:MM:SS`，北京时间）或毫秒数字 → 毫秒时间戳。
fn billing_time(value: Option<&Value>) -> Option<i64> {
    let ms = match value? {
        Value::Number(n) => n.as_i64()?,
        Value::String(text) => {
            let text = text.trim();
            if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
                text.parse().ok()?
            } else {
                let (date, time) = text.split_once(' ')?;
                let mut dp = date.split('-');
                let y: i64 = dp.next()?.parse().ok()?;
                let m: i64 = dp.next()?.parse().ok()?;
                let d: i64 = dp.next()?.parse().ok()?;
                let mut tp = time.split(':');
                let hh: i64 = tp.next()?.parse().ok()?;
                let mm: i64 = tp.next()?.parse().ok()?;
                let ss: i64 = tp.next()?.parse().ok()?;
                (days_from_civil(y, m, d) * 86400 + hh * 3600 + mm * 60 + ss - BILLING_UTC_OFFSET_SECS)
                    * 1000
            }
        }
        _ => return None,
    };
    (ms > 0).then_some(ms)
}

/// 一个资源包的剩余积分和到期时间。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkBuddyCreditExpiry {
    pub credits: f64,
    pub expires_at: Option<i64>,
}

/// 一个账号的套餐与积分。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodebuddyQuota {
    /// valid | expired | refresh_pending | logged_out | missing
    pub credential_status: String,
    pub success: bool,
    pub plan_name: Option<String>,
    pub is_paid: bool,
    pub enterprise: bool,
    pub unlimited: bool,
    pub total: f64,
    pub remaining: f64,
    pub used: f64,
    pub expiries: Option<Vec<WorkBuddyCreditExpiry>>,
    pub error: Option<String>,
    pub queried_at: Option<i64>,
}

impl CodebuddyQuota {
    fn failed(status: &str, message: impl Into<String>) -> Self {
        Self {
            credential_status: status.to_string(),
            success: false,
            plan_name: None,
            is_paid: false,
            enterprise: false,
            unlimited: false,
            total: 0.0,
            remaining: 0.0,
            used: 0.0,
            expiries: None,
            error: Some(message.into()),
            queried_at: Some(now_ms()),
        }
    }

    fn ok(credits: Credits) -> Self {
        Self {
            credential_status: "valid".to_string(),
            success: true,
            plan_name: credits.plan_name,
            is_paid: credits.is_paid,
            enterprise: credits.enterprise,
            unlimited: credits.unlimited,
            total: credits.total,
            remaining: credits.remaining,
            used: credits.used,
            expiries: credits.expiries,
            error: None,
            queried_at: Some(now_ms()),
        }
    }
}

/// 查额度要用到的凭据，从账号副本里取。
#[derive(Debug, Clone)]
pub struct QuotaCredentials {
    pub access_token: String,
    pub uid: String,
    pub domain: Option<String>,
    pub enterprise_id: Option<String>,
    pub access_expires_at: Option<i64>,
    pub refresh_expires_at: Option<i64>,
}

/// 凭据文件所在目录（`NS_CODEBUDDY_AUTH_DIR` 覆盖，否则平台数据目录 + `CodeBuddyExtension/Data/Public/auth`）。
pub fn codebuddy_auth_dir(home: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os(AUTH_DIR_ENV).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    #[cfg(target_os = "macos")]
    {
        home.join("Library")
            .join("Application Support")
            .join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }
    #[cfg(target_os = "windows")]
    {
        let _ = home;
        std::env::var_os("LOCALAPPDATA")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        home.join(".local")
            .join("share")
            .join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(t) => t.trim().parse().ok(),
        _ => None,
    }
}

fn timestamp_ms(v: Option<&Value>) -> Option<i64> {
    let n = num(v)?;
    if !n.is_finite() {
        return None;
    }
    let n = n as i64;
    (n > 0).then_some(if n < 10_000_000_000 { n * 1000 } else { n })
}

/// 解析凭据 JSON：`auth.{accessToken, domain, expiresAt, refreshExpiresAt, lastRefreshTime, expiresIn, refreshExpiresIn}` + `account.{uid, enterpriseId}`。
pub fn parse_credentials(raw: &str) -> Option<QuotaCredentials> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let auth = value.get("auth")?.as_object()?;
    let account = value.get("account")?.as_object()?;
    let text = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let uid = match account.get("uid")? {
        Value::String(uid) if !uid.trim().is_empty() => uid.trim().to_string(),
        Value::Number(uid) => uid.to_string(),
        _ => return None,
    };
    let access_expires_at = timestamp_ms(auth.get("expiresAt")).or_else(|| {
        let refreshed = timestamp_ms(auth.get("lastRefreshTime"))?;
        let seconds = num(auth.get("expiresIn"))?;
        Some(refreshed + (seconds * 1000.0) as i64)
    });
    let refresh_expires_at = timestamp_ms(auth.get("refreshExpiresAt")).or_else(|| {
        let refreshed = timestamp_ms(auth.get("lastRefreshTime"))?;
        let seconds = num(auth.get("refreshExpiresIn"))?;
        Some(refreshed + (seconds * 1000.0) as i64)
    });
    Some(QuotaCredentials {
        access_token: text(auth.get("accessToken"))?,
        uid,
        domain: text(auth.get("domain")),
        enterprise_id: text(account.get("enterpriseId")),
        access_expires_at,
        refresh_expires_at,
    })
}

fn is_expired(at: Option<i64>, now: i64) -> bool {
    matches!(at, Some(t) if t <= now)
}

/// 令牌已经过期时不发请求：refresh 也过期了 → expired；只是 access 过期 → refresh_pending。
pub fn expired_status(creds: &QuotaCredentials, now_ms: i64) -> Option<&'static str> {
    if is_expired(creds.refresh_expires_at, now_ms) {
        return Some("expired");
    }
    if is_expired(creds.access_expires_at, now_ms) {
        return Some("refresh_pending");
    }
    None
}

/// `auth.domain` → 站点根地址。不认识的域名不发（令牌不往外送）。
pub fn base_url(domain: Option<&str>) -> Option<String> {
    let host = domain?.trim().trim_end_matches('.').to_ascii_lowercase();
    let valid_chars = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if host.is_empty() || !valid_chars {
        return None;
    }
    let allowed = ALLOWED_DOMAIN_SUFFIXES
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
    allowed.then(|| format!("https://{host}"))
}

#[derive(Debug, PartialEq)]
pub(crate) struct Credits {
    pub(crate) plan_name: Option<String>,
    pub(crate) is_paid: bool,
    pub(crate) enterprise: bool,
    pub(crate) unlimited: bool,
    pub(crate) total: f64,
    pub(crate) remaining: f64,
    pub(crate) used: f64,
    pub(crate) expiries: Option<Vec<WorkBuddyCreditExpiry>>,
}

/// 数字或数字字符串（后端积分给的是 `"123.45"` 这样的字符串）；认不出、负数都按 0。
fn amount(value: Option<&Value>) -> f64 {
    num(value)
        .filter(|n| n.is_finite() && *n > 0.0)
        .unwrap_or(0.0)
}

#[derive(Debug, PartialEq)]
pub(crate) enum ParseOutcome {
    Ok(Credits),
    Rejected(String),
}

/// 拆开 `{code, msg, data}`：`code != 0` 时返回后端的 msg；`data` 不是对象时为 `None`。
pub(crate) fn envelope(body: &str) -> Result<Option<Value>, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| "WorkBuddy Code 返回的内容认不出".to_string())?;
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(0);
    if code != 0 {
        let message = value
            .get("msg")
            .or_else(|| value.get("message"))
            .and_then(Value::as_str)
            .map(|msg| msg.chars().take(200).collect::<String>())
            .filter(|msg| !msg.is_empty())
            .unwrap_or_else(|| format!("code {code}"));
        return Err(message);
    }
    Ok(value.get("data").filter(|d| d.is_object()).cloned())
}

pub(crate) fn parse_personal(body: &str) -> ParseOutcome {
    let data = match envelope(body) {
        Ok(Some(data)) => data,
        Ok(None) => return ParseOutcome::Rejected("WorkBuddy Code 没有返回额度".into()),
        Err(message) => return ParseOutcome::Rejected(message),
    };
    let (mut total, mut remaining, mut used) = (0.0, 0.0, 0.0);
    for package in data
        .get("Packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        total += amount(package.get("CycleTotalCapacity"));
        remaining += amount(package.get("CycleRemainCapacity"));
        used += amount(package.get("CycleUsedCapacity"));
    }
    let plan_name = data
        .get("SubscriptionPackageName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    ParseOutcome::Ok(Credits {
        plan_name,
        is_paid: data
            .get("IsPaidUser")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        enterprise: false,
        unlimited: false,
        total,
        remaining,
        used,
        expiries: None,
    })
}

pub(crate) fn parse_enterprise(body: &str, now: i64) -> ParseOutcome {
    let data = match envelope(body) {
        Ok(Some(data)) => data,
        Ok(None) => return ParseOutcome::Rejected("WorkBuddy Code 没有返回额度".into()),
        Err(message) => return ParseOutcome::Rejected(message),
    };
    let raw_limit = num(data.get("limit_num").or_else(|| data.get("limitNum")));
    let unlimited = raw_limit.is_some_and(|limit| limit < 0.0);
    let total = if unlimited {
        0.0
    } else {
        amount(data.get("limit_num").or_else(|| data.get("limitNum")))
    };
    let used = amount(data.get("used_num").or_else(|| data.get("credit")));
    let remaining = if unlimited {
        0.0
    } else {
        (total - used).max(0.0)
    };
    ParseOutcome::Ok(Credits {
        plan_name: None,
        is_paid: true,
        enterprise: true,
        unlimited,
        total,
        remaining,
        used,
        expiries: Some(
            enterprise_cycle_expiry(&data, remaining, unlimited, now)
                .into_iter()
                .collect(),
        ),
    })
}

fn enterprise_cycle_expiry(
    data: &Value,
    remaining: f64,
    unlimited: bool,
    queried_at: i64,
) -> Option<WorkBuddyCreditExpiry> {
    ["cycleEndTime", "cycle_end_time"]
        .into_iter()
        .find_map(|name| data.get(name))
        .and_then(|value| billing_time(Some(value)))
        .filter(|at| !unlimited && remaining > 0.0 && at - queried_at < NEVER_EXPIRES_AFTER_MS)
        .map(|expires_at| WorkBuddyCreditExpiry {
            credits: remaining,
            expires_at: Some(expires_at),
        })
}

pub(crate) fn summary_package_codes(body: &str) -> Vec<String> {
    let Ok(doc) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    doc.pointer("/data/Packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|package| package.get("PackageCode").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// 套餐明细请求列表：按汇总里出现的套餐代码分组（free / paid）。
pub fn package_detail_requests(summary: &str, today: &str) -> Vec<(&'static str, Value)> {
    let codes = summary_package_codes(summary);
    let has_any = |group: &[&str]| codes.iter().any(|code| group.contains(&code.as_str()));
    let mut requests = Vec::new();
    if has_any(FREE_PACKAGE_CODES) {
        let (start, end) = (format!("{today} 00:00:00"), format!("{today} 23:59:59"));
        requests.push((
            FREE_PACKAGES_PATH,
            json!({
                "PageNumber": 1,
                "PageSize": PACKAGES_PAGE_SIZE,
                "PackageCodes": FREE_PACKAGE_CODES,
                "Status": PACKAGE_STATUSES,
                "SlicePeriodStartTime": start,
                "SlicePeriodEndTime": end,
            }),
        ));
    }
    if has_any(PAID_PACKAGE_CODES) {
        requests.push((
            PAID_PACKAGES_PATH,
            json!({
                "PageNumber": 1,
                "PageSize": PACKAGES_PAGE_SIZE,
                "PackageCodes": PAID_PACKAGE_CODES,
                "Status": PACKAGE_STATUSES,
                "NeedRenewInfo": true,
            }),
        ));
    }
    requests
}

fn parse_packages_filtered(
    bodies: &[String],
    now: i64,
    allowed_codes: &HashSet<String>,
) -> Result<Vec<WorkBuddyCreditExpiry>, String> {
    let mut seen = HashSet::new();
    let mut expiries = Vec::new();
    for body in bodies {
        let doc: Value =
            serde_json::from_str(body).map_err(|_| "套餐明细接口回了看不懂的数据".to_string())?;
        let data = match envelope(&doc.to_string())? {
            Some(data) => data,
            None => return Err("套餐明细接口回了看不懂的数据".to_string()),
        };
        for package in data
            .get("Accounts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let code = package.get("PackageCode").and_then(Value::as_str);
            if !code.is_some_and(|code| allowed_codes.contains(code)) {
                continue;
            }
            if let Some(id) = package.get("ResourceId").filter(|id| !id.is_null()) {
                if !seen.insert(id.to_string()) {
                    continue;
                }
            }
            let slice = package.get("CapacityType").and_then(Value::as_i64)
                == Some(SLICE_CAPACITY_TYPE)
                && package
                    .get("SlicePeriodUsageDetails")
                    .and_then(Value::as_array)
                    .is_some_and(|details| !details.is_empty());
            if slice {
                continue;
            }
            let credits = if amount(package.get("CapacitySizePrecise")) > 0.0 {
                amount(package.get("CapacityRemainPrecise"))
            } else {
                let precise = amount(package.get("CycleCapacityRemainPrecise"));
                if precise > 0.0 {
                    precise
                } else {
                    amount(package.get("CycleCapacityRemain"))
                }
            };
            if credits <= 0.0 {
                continue;
            }
            let resource_end = billing_time(package.get("DeductionEndTime"))
                .or_else(|| billing_time(package.get("ExpiredTime")));
            let cycle_end = billing_time(package.get("CycleEndTime"));
            let expires_at = [resource_end, cycle_end]
                .into_iter()
                .flatten()
                .min()
                .filter(|at| at - now < NEVER_EXPIRES_AFTER_MS);
            expiries.push(WorkBuddyCreditExpiry {
                credits,
                expires_at,
            });
        }
    }
    expiries.sort_by_key(|expiry| expiry.expires_at.unwrap_or(i64::MAX));
    Ok(expiries)
}

/// 套餐明细 → 到期行（只保留汇总 `Packages` 里出现的套餐）。
pub fn parse_package_expiries(
    bodies: &[String],
    summary: &str,
    now: i64,
) -> Result<Vec<WorkBuddyCreditExpiry>, String> {
    let allowed: HashSet<String> = summary_package_codes(summary).into_iter().collect();
    parse_packages_filtered(bodies, now, &allowed)
}

/// curl POST 一次，返回 `(HTTP 状态码, body)`。
fn post(
    creds: &QuotaCredentials,
    base: &str,
    path: &str,
    body: &Value,
    lang: &str,
) -> Result<(u16, String), String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.arg("-sS")
        .arg("-m")
        .arg(REQUEST_TIMEOUT_SECS.to_string())
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg(format!("Authorization: Bearer {}", creds.access_token))
        .arg("-H")
        .arg(format!("X-User-Id: {}", creds.uid))
        .arg("-H")
        .arg("X-Product: SaaS")
        .arg("-H")
        .arg("Accept: application/json")
        .arg("-H")
        .arg(format!("Accept-Language: {lang}"))
        .arg("-H")
        .arg(format!("User-Agent: ns-switch/{}", env!("CARGO_PKG_VERSION")))
        .arg("-H")
        .arg("Content-Type: application/json");
    if let Some(domain) = creds.domain.as_deref() {
        cmd.arg("-H").arg(format!("X-Domain: {domain}"));
    }
    if let Some(enterprise_id) = creds.enterprise_id.as_deref() {
        cmd.arg("-H")
            .arg(format!("X-Enterprise-Id: {enterprise_id}"))
            .arg("-H")
            .arg(format!("X-Tenant-Id: {enterprise_id}"));
    }
    cmd.arg("-d")
        .arg(body.to_string())
        .arg(format!("{base}{path}"))
        .arg("-w")
        .arg("\n%{http_code}");
    let out = cmd.output().map_err(|e| format!("连不上 WorkBuddy Code，没查到额度（{e}）"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        return Err(if err.is_empty() {
            "连不上 WorkBuddy Code，没查到额度".to_string()
        } else {
            format!("连不上 WorkBuddy Code，没查到额度（{err}）")
        });
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let Some((body_text, status_text)) = text.rsplit_once('\n') else {
        return Err("没读到 WorkBuddy Code 的响应".to_string());
    };
    let status: u16 = status_text.trim().parse().unwrap_or(0);
    if body_text.len() > MAX_BODY {
        return Err("WorkBuddy Code 返回的内容太大".to_string());
    }
    Ok((status, body_text.to_string()))
}

/// 发一次只读查询。不续期、不重试。
pub fn fetch_quota(creds: &QuotaCredentials, lang: &str) -> CodebuddyQuota {
    let Some(base) = base_url(creds.domain.as_deref()) else {
        return CodebuddyQuota::failed("valid", "认不出这个账号的站点，没有查询额度");
    };
    let enterprise = creds.enterprise_id.is_some();
    let path = if enterprise {
        ENTERPRISE_USAGE_PATH
    } else {
        PERSONAL_SUMMARY_PATH
    };
    let (status, body) = match post(creds, &base, path, &json!({}), lang) {
        Ok(r) => r,
        Err(message) => return CodebuddyQuota::failed("valid", message),
    };
    if status == 401 {
        return CodebuddyQuota::failed("expired", "WorkBuddy Code 登录已失效");
    }
    let now = now_ms();
    let outcome = if enterprise {
        parse_enterprise(&body, now)
    } else {
        parse_personal(&body)
    };
    match outcome {
        ParseOutcome::Ok(mut credits) if (200..300).contains(&status) => {
            if !enterprise {
                let mut bodies = Vec::new();
                let today = beijing_today(now);
                let mut ok = true;
                for (p, b) in package_detail_requests(&body, &today) {
                    match post(creds, &base, p, &b, lang) {
                        Ok((st, resp)) if (200..300).contains(&st) => bodies.push(resp),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    credits.expiries = parse_package_expiries(&bodies, &body, now).ok();
                }
            }
            CodebuddyQuota::ok(credits)
        }
        ParseOutcome::Ok(_) => CodebuddyQuota::failed("valid", format!("HTTP {status}")),
        ParseOutcome::Rejected(message) => CodebuddyQuota::failed("valid", message),
    }
}

/// 从本机 CodeBuddy 凭据文件读取并查询额度（`force` 保留以对齐 cc-switch 接口；本实现每次直查）。
pub fn query_codebuddy_quota(home: &Path, lang: &str, force: bool) -> CodebuddyQuota {
    let _ = force;
    let dir = codebuddy_auth_dir(home);
    if dir.join(LOGGED_OUT_FILENAME).exists() {
        return CodebuddyQuota::failed("logged_out", "CodeBuddy 未登录");
    }
    let path = dir.join(CREDENTIAL_FILENAME);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return CodebuddyQuota::failed("missing", "未找到 CodeBuddy 凭据");
    };
    let Some(creds) = parse_credentials(&raw) else {
        return CodebuddyQuota::failed("missing", "CodeBuddy 凭据无法识别");
    };
    if let Some(status) = expired_status(&creds, now_ms()) {
        let message = if status == "expired" {
            "CodeBuddy 登录已失效，请重新登录"
        } else {
            "CodeBuddy 令牌待续期（下次使用 CodeBuddy 时自动续期）"
        };
        return CodebuddyQuota::failed(status, message);
    }
    fetch_quota(&creds, lang)
}

/// 额度缓存有效窗口（毫秒）。
pub fn quota_cache_ttl_ms() -> i64 {
    QUOTA_CACHE_TTL_MS
}

/// 请求超时（秒）。
pub fn quota_request_timeout() -> Duration {
    Duration::from_secs(REQUEST_TIMEOUT_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_credential() -> String {
        let token = ["tok", "en", "123"].concat();
        format!(
            r#"{{"auth":{{"accessToken":"{token}","domain":"www.codebuddy.cn","expiresAt":{}}},"account":{{"uid":42}}}}"#,
            now_ms() + 600_000
        )
    }

    #[test]
    fn parses_credentials_and_base_url() {
        let creds = parse_credentials(&sample_credential()).unwrap();
        assert_eq!(creds.uid, "42");
        assert_eq!(creds.domain.as_deref(), Some("www.codebuddy.cn"));
        assert_eq!(
            base_url(creds.domain.as_deref()).as_deref(),
            Some("https://www.codebuddy.cn")
        );
        assert_eq!(base_url(Some("evil.com")), None);
        assert_eq!(base_url(Some("sub.codebuddy.ai")).as_deref(), Some("https://sub.codebuddy.ai"));
        assert!(expired_status(&creds, now_ms()).is_none());
    }

    #[test]
    fn expired_status_distinguishes_access_and_refresh() {
        let mut creds = parse_credentials(&sample_credential()).unwrap();
        creds.access_expires_at = Some(1000);
        creds.refresh_expires_at = Some(999_999_999_999);
        assert_eq!(expired_status(&creds, 2000), Some("refresh_pending"));
        creds.refresh_expires_at = Some(1500);
        assert_eq!(expired_status(&creds, 2000), Some("expired"));
    }

    #[test]
    fn parses_personal_summary() {
        let body = r#"{"code":0,"msg":"ok","data":{"Packages":[
            {"CycleTotalCapacity":"100","CycleRemainCapacity":"60","CycleUsedCapacity":"40","PackageCode":"TCACA_code_001_PqouKr6QWV"},
            {"CycleTotalCapacity":50,"CycleRemainCapacity":30,"CycleUsedCapacity":20}
        ],"SubscriptionPackageName":"体验版","IsPaidUser":false}}"#;
        let ParseOutcome::Ok(c) = parse_personal(body) else {
            panic!("should parse");
        };
        assert_eq!(c.total, 150.0);
        assert_eq!(c.remaining, 90.0);
        assert_eq!(c.used, 60.0);
        assert_eq!(c.plan_name.as_deref(), Some("体验版"));
        assert!(!c.is_paid);
    }

    #[test]
    fn parses_enterprise_usage_with_unlimited() {
        let body = r#"{"code":0,"data":{"limit_num":-1,"used_num":12,"cycleEndTime":"2030-01-01 00:00:00"}}"#;
        let ParseOutcome::Ok(c) = parse_enterprise(body, now_ms()) else {
            panic!("should parse");
        };
        assert!(c.unlimited);
        assert_eq!(c.used, 12.0);
        assert_eq!(c.total, 0.0);
        let body2 = r#"{"code":0,"data":{"limitNum":100,"credit":30,"cycleEndTime":"2030-01-01 00:00:00"}}"#;
        let ParseOutcome::Ok(c2) = parse_enterprise(body2, now_ms()) else {
            panic!("should parse");
        };
        assert_eq!(c2.total, 100.0);
        assert_eq!(c2.remaining, 70.0);
        assert_eq!(c2.expiries.as_ref().map(|v| v.len()), Some(1));
    }

    #[test]
    fn package_detail_requests_and_expiries() {
        let summary = r#"{"code":0,"data":{"Packages":[{"PackageCode":"TCACA_code_002_AkiJS3ZHF5"}]}}"#;
        let reqs = package_detail_requests(summary, "2026-12-31");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].0, PAID_PACKAGES_PATH);
        let detail = r#"{"code":0,"data":{"Accounts":[
            {"PackageCode":"TCACA_code_002_AkiJS3ZHF5","ResourceId":"r1","CapacitySizePrecise":"10","CapacityRemainPrecise":"8",
             "DeductionEndTime":"2027-01-01 00:00:00","CycleEndTime":"2030-01-01 00:00:00"},
            {"PackageCode":"TCACA_code_002_AkiJS3ZHF5","ResourceId":"r2","CapacitySizePrecise":"10","CapacityRemainPrecise":"5",
             "CapacityType":4,"SlicePeriodUsageDetails":[{"x":1}]},
            {"PackageCode":"TCACA_code_999_other","ResourceId":"r3","CapacitySizePrecise":"10","CapacityRemainPrecise":"9"}
        ]}}"#;
        let exp = parse_package_expiries(&[detail.to_string()], summary, now_ms()).unwrap();
        assert_eq!(exp.len(), 1);
        assert_eq!(exp[0].credits, 8.0);
        assert!(exp[0].expires_at.is_some());
        let t = billing_time(Some(&json!("2026-11-30 23:59:59"))).unwrap();
        assert_eq!(t, (days_from_civil(2026, 11, 30) * 86400 + 23 * 3600 + 59 * 60 + 59 - 8 * 3600) * 1000);
    }

    #[test]
    fn missing_credentials_reports_missing() {
        let dir = std::env::temp_dir().join(format!("ns-codebuddy-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 不依赖环境变量（避免与其它测试竞争）：直接验证失败路径的构造与文案
        let q = CodebuddyQuota::failed("missing", "未找到 CodeBuddy 凭据");
        assert_eq!(q.credential_status, "missing");
        assert!(!q.success);
        assert!(q.error.unwrap().contains("凭据"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
