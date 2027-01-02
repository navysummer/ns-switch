//! 供应商行 → 目标值投影：把 `settings_config` 转成对应工具的补丁。
//!
//! 纯函数：不读写文件。每个工具一个投影器，返回 `JsonPatch` 或 `TomlPatch`。

use serde_json::Value;

use super::floor;
use super::json::{ClearScope, JsonPatch};
use super::patch::KeyPath;
use super::toml::{TomlClearScope, TomlPatch, item_from_json};
use super::dotenv::EnvPatch;
use super::yaml::{YamlListUpsert, YamlPatch};



/// Claude Code：`~/.claude/settings.json`。
///
/// 地板 = `env` 内 `ANTHROPIC_*`/`AWS_*`/`VERTEX_REGION_*` 前缀 + 命名键 +
/// `CLAUDE_CODE_USE_*` 协议选择器 + `CLAUDE_CODE_SKIP_*_AUTH` + 顶层 `apiKeyHelper`。
pub fn claude_patch(settings_config: &Value) -> JsonPatch {
    let mut patch = JsonPatch {
        clear: vec![ClearScope {
            parent: KeyPath::from("env"),
            is_floor: floor::claude_floor_env,
        }],
        ..Default::default()
    };

    // env 关键字段
    if let Some(env) = settings_config.get("env").and_then(Value::as_object) {
        for (key, value) in env {
            if floor::claude_floor_env(key) {
                patch.set.push((KeyPath::from("env").child(key), value.clone()));
            }
        }
    }

    // 顶层 apiKeyHelper（键名）
    if let Some(helper) = settings_config.get("apiKeyHelper").and_then(Value::as_str) {
        patch.set.push((KeyPath::from("apiKeyHelper"), Value::String(helper.into())));
    }

    patch
}

/// Codex：`~/.codex/config.toml`。
///
/// 地板 = 顶层 `model` + `model_provider` + `model_catalog_json` + `[model_providers.*]` 表。
pub fn codex_patch(settings_config: &Value) -> TomlPatch {
    let mut patch = TomlPatch::default();

    // config 对象内的关键字段
    if let Some(config) = settings_config.get("config").and_then(Value::as_object) {
        for (key, value) in config {
            if codex_floor(key) {
                let item = item_from_json(value);
                match key.as_str() {
                    "model_providers" => {
                        // 整表替换：清掉旧的供应商表，写入目标表
                        patch.remove.push(KeyPath::from("model_providers"));
                        patch.set.push((KeyPath::from("model_providers"), item));
                    }
                    _ => patch.set.push((KeyPath::from(key.as_str()), item)),
                }
            }
        }
    }

    // auth 关键字段
    if let Some(auth) = settings_config.get("auth").and_then(Value::as_object) {
        for (key, value) in auth {
            if codex_auth_floor(key) {
                patch.set.push((KeyPath::from("auth").child(key), item_from_json(value)));
            }
        }
    }

    patch
}

/// Codex 统一会话历史：把补丁的 `model_provider` 改写为固定桶 `unified_id`，
/// `model_providers` 表只保留指向同一上游的 `[model_providers.<unified_id>]` 条目。
/// 这样不同供应商切换后新会话仍记在同一个 provider 桶，历史不断裂。
pub fn codex_patch_unified(settings_config: &Value, unified_id: &str) -> TomlPatch {
    let base = codex_patch(settings_config);
    let mut patch = TomlPatch::default();
    let mut provider_item: Option<toml_edit::Item> = None;
    let mut base_url = String::new();
    let mut wire_api = String::from("chat");
    let mut requires_auth = false;
    for (path, item) in &base.set {
        let key = path.to_string();
        match key.as_str() {
            "model_provider" => {
                // 丢弃原 model_provider（后面统一写 unified_id）
            }
            "model_providers" => {
                // 从旧表取第一个 provider 条目（保留 base_url/wire_api/env_key 等）
                if let Some(tbl) = item.as_table() {
                    if let Some((_, entry)) = tbl.iter().next() {
                        let mut entry = entry.clone();
                        if let Some(t) = entry.as_table_mut() {
                            if let Some(b) = t.get("base_url").and_then(|v| v.as_str()) {
                                base_url = b.to_string();
                            }
                            if let Some(w) = t.get("wire_api").and_then(|v| v.as_str()) {
                                wire_api = w.to_string();
                            }
                            requires_auth = t
                                .get("requires_openai_auth")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            t.remove("name");
                        }
                        provider_item = Some(entry);
                    }
                }
            }
            _ => patch.set.push((path.clone(), item.clone())),
        }
    }
    // 移除旧表（先删后写）
    patch.remove.push(KeyPath::from("model_providers"));
    let mut entry = provider_item.unwrap_or_else(|| {
        item_from_json(&serde_json::json!({
            "base_url": if base_url.is_empty() { "https://api.openai.com/v1" } else { &base_url },
            "wire_api": wire_api,
        }))
    });
    if let Some(t) = entry.as_table_mut() {
        t.insert("name", toml_edit::value("ns-switch"));
        if requires_auth || base_url.is_empty() {
            t.insert("requires_openai_auth", toml_edit::value(true));
        }
        if t.get("base_url").is_none() {
            t.insert("base_url", toml_edit::value("https://api.openai.com/v1"));
        }
        if t.get("wire_api").is_none() {
            t.insert("wire_api", toml_edit::value("responses"));
        }
    }
    let mut tbl = toml_edit::Table::new();
    tbl.insert(unified_id, entry);
    patch.set.push((
        KeyPath::from("model_providers"),
        toml_edit::Item::Table(tbl),
    ));
    patch.set.push((
        KeyPath::from("model_provider"),
        toml_edit::value(unified_id),
    ));
    patch
}

fn codex_floor(key: &str) -> bool {
    matches!(
        key,
        "model" | "model_provider" | "model_catalog_json" | "model_providers"
    )
}

fn codex_auth_floor(key: &str) -> bool {
    matches!(
        key,
        "OPENAI_API_KEY" | "OPENAI_BASE_URL" | "ANTHROPIC_API_KEY" | "ANTHROPIC_BASE_URL"
    )
}

/// Gemini：`~/.gemini/settings.json` + `~/.gemini/.env`。
///
/// 地板 = env 内 `GEMINI_API_KEY`/`GEMINI_BASE_URL`/`GEMINI_MODEL` 等。
pub fn gemini_settings_patch(settings_config: &Value) -> JsonPatch {
    let mut patch = JsonPatch::default();
    if let Some(env) = settings_config.get("env").and_then(Value::as_object) {
        for (key, value) in env {
            if gemini_floor(key) {
                patch.set.push((KeyPath::from("env").child(key), value.clone()));
            }
        }
    }
    patch
}

fn gemini_floor(key: &str) -> bool {
    matches!(
        key,
        "GEMINI_API_KEY"
            | "GEMINI_BASE_URL"
            | "GEMINI_MODEL"
            | "GOOGLE_API_KEY"
            | "GEMINI_SMALL_FAST_MODEL"
    )
}

/// Gemini `.env` 的键（从 settings_config 提取）。
pub fn gemini_env_entries(settings_config: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(env) = settings_config.get("env").and_then(Value::as_object) {
        for (key, value) in env {
            if gemini_floor(key) {
                out.push((key.clone(), super::dotenv::env_value(value)));
            }
        }
    }
    out
}


// ===========================================================================
// Grok Build：`~/.grok/config.toml`。
// ===========================================================================
//
// 官方格式：自定义模型用 `[model.<id>]` 表（base_url/api_key/name/model），
// 默认模型用 `[models] default = "<id>"`。地板 = 我们写入的 `[model.*]` 条目
// + `[models] default`。供应商行来自预设的 `env` 形状
// （ANTHROPIC_BASE_URL/ANTHROPIC_AUTH_TOKEN/ANTHROPIC_MODEL），投影时转换。

/// Grok Build 供应商条目的 TOML 段名（`[model.<id>]`）。
fn grok_model_key(id: &str) -> String {
    format!("model.{}", id)
}

/// 从 settings_config（`env` 形状）提取 Grok Build 端点/凭据/模型。
fn grok_fields(cfg: &Value) -> (String, String, String) {
    let s = |k: &str| {
        cfg.get("env")
            .and_then(|e| e.get(k))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    (
        s("ANTHROPIC_BASE_URL"),
        s("ANTHROPIC_AUTH_TOKEN"),
        s("ANTHROPIC_MODEL"),
    )
}

/// Grok Build `[model.<id>]` 条目（含名字与模型 id）。
fn grok_model_item(id: &str, base: &str, key: &str, model: &str) -> toml_edit::Item {
    item_from_json(&serde_json::json!({
        "name": id,
        "base_url": base,
        "api_key": key,
        "model": model,
    }))
}

/// Grok Build：`~/.grok/config.toml`。
///
/// 地板 = 我们写过的 `[model.*]` 段 + `[models] default`。切换供应商时清掉旧
/// 供应商条目，写入目标 `[model.<id>]`，并把 `[models] default` 指到它。
pub fn grok_patch(id: &str, settings_config: &Value) -> TomlPatch {
    let (base, key, model) = grok_fields(settings_config);
    let mut patch = TomlPatch::default();

    // 清掉上次写入的 `[model.<id>]` 段（地板：Grok 的 `[model.*]` 全部是
    // 自定义模型端点表，切换供应商时归 ns-switch 管辖），保留用户自有段
    // （`[models]`/`[ui]`/`[auth]` 等顶层表）。
    patch.clear.push(TomlClearScope {
        parent: KeyPath::from("model"),
        is_floor: |_| true,
    });

    // 写入目标模型段。
    patch.set.push((
        KeyPath::from(grok_model_key(id).as_str()),
        grok_model_item(id, &base, &key, &model),
    ));
    // 默认模型指向该段。
    patch.set.push((
        KeyPath::from("models").child("default"),
        item_from_json(&serde_json::json!(id)),
    ));
    patch
}

/// 路由模式下 Grok Build `config.toml` 补丁：`[model.<id>]` 指向本地代理。
pub fn grok_routing_patch(id: &str, port: u16) -> TomlPatch {
    let base = format!("http://{ROUTING_HOST}:{port}");
    let mut patch = TomlPatch::default();
    patch.set.push((
        KeyPath::from(grok_model_key(id).as_str()),
        grok_model_item(id, &base, ROUTING_PLACEHOLDER_KEY, id),
    ));
    patch.set.push((
        KeyPath::from("models").child("default"),
        item_from_json(&serde_json::json!(id)),
    ));
    patch
}
// ===========================================================================
// 共存式工具（additive）：把供应商 upsert 进工具自身配置，工具内再选。
// 补丁只动该供应商的条目，不删其他供应商、不碰用户自有字段。
// ===========================================================================

/// 从 settings_config 提取 `{baseUrl, apiKey, model}`（json_tool 生成的统一形状）。
fn json_tool_fields(cfg: &Value) -> (String, String, String) {
    let s = |k: &str| {
        cfg.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    (s("baseUrl"), s("apiKey"), s("model"))
}

/// OpenCode：`provider.<id>`（V1 声明）写供应商；顶层 `model` 写 `<id>/<model>`。
pub fn opencode_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    // V1 声明：SDK 包 + options + 模型目录。
    let mut models = serde_json::Map::new();
    if !model.is_empty() {
        models.insert(
            model.clone(),
            serde_json::json!({ "name": model, "reasoning": true }),
        );
    }
    patch.set.push((
        KeyPath::from("provider").child(id),
        serde_json::json!({
            "npm": "@ai-sdk/openai-compatible",
            "name": model,
            "options": {
                "baseURL": base_url,
                "apiKey": api_key,
                "setCacheKey": true,
            },
            "models": models,
        }),
    ));
    if !model.is_empty() {
        patch.set.push((
            KeyPath::from("model"),
            Value::String(format!("{id}/{model}")),
        ));
    }
    patch
}

/// OpenClaw：`models.providers.<id>` 写供应商（`models.mode` 保持 merge）。
pub fn openclaw_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.set.push((
        KeyPath::from("models").child("providers").child(id),
        serde_json::json!({
            "baseUrl": base_url,
            "apiKey": api_key,
            "api": "openai-completions",
            "models": [{
                "id": model,
                "name": model,
                "contextWindow": 200000,
            }],
        }),
    ));
    patch
}

/// Pi：`models.json` 顶层 `<id>` 写供应商（`name`/`baseUrl`/`api`/`apiKey`/`models`）。
pub fn pi_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.set.push((
        KeyPath::from(id),
        serde_json::json!({
            "name": model,
            "baseUrl": base_url,
            "api": "openai-completions",
            "apiKey": api_key,
            "models": [{
                "id": model,
                "name": model,
                "contextWindow": 200000,
            }],
        }),
    ));
    patch
}

/// Step Code：`models.json` 的 `providers.<id>`（`baseUrl`/`apiKey`/`api`/`models[]`）。
///
/// 对照 cc-switch `stepcode_config.rs`：provider 节点要求 `name`（可选）、`baseUrl`、
/// `apiKey`、`api`（token 字符串）与 `models` 数组（每项 `id` + `name`）。
pub fn stepcode_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.set.push((
        KeyPath(vec!["providers".into(), id.into()]),
        serde_json::json!({
            "name": if model.is_empty() { id } else { &model },
            "baseUrl": base_url,
            "apiKey": api_key,
            "api": "openai-completions",
            "models": [{
                "id": model,
                "name": model,
            }],
        }),
    ));
    patch
}

/// CodeBuddy：`models.json` 的 `models[]` 按 `id` upsert（`url`/`apiKey`/`api`）。
///
/// 对照 cc-switch `codebuddy_config.rs`：条目字段 `id`/`name`/`vendor`/`url`/`apiKey`/`api`。
pub fn codebuddy_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.list_upsert.push(crate::json::JsonListUpsert {
        parent: KeyPath::from("models"),
        match_field: "id".into(),
        match_value: id.to_string(),
        entry: serde_json::json!({
            "id": id,
            "name": model,
            "vendor": id,
            "url": base_url,
            "apiKey": api_key,
            "api": "openai-completions",
        }),
    });
    patch
}

/// WorkBuddy：`models.json` 的 `models[]` 按 `id` upsert（归属标记 `ccSwitchProviderId`）。
pub fn workbuddy_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.list_upsert.push(crate::json::JsonListUpsert {
        parent: KeyPath::from("models"),
        match_field: "id".into(),
        match_value: id.to_string(),
        entry: serde_json::json!({
            "id": id,
            "name": model,
            "vendor": id,
            "url": base_url,
            "apiKey": api_key,
            "api": "openai-completions",
            "ccSwitchProviderId": id,
        }),
    });
    patch
}

/// GitHub Copilot CLI（BYOK）：`providers.json` 的 `providers[]` + `models[]`。
///
/// 对照 cc-switch `copilot_config.rs`：provider 条目 `{name=卡片 id, type, wireApi,
/// baseUrl, apiKey}`；模型条目 `{id, provider=卡片 id, wireModel}`。
pub fn copilot_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.list_upsert.push(crate::json::JsonListUpsert {
        parent: KeyPath::from("providers"),
        match_field: "name".into(),
        match_value: id.to_string(),
        entry: serde_json::json!({
            "name": id,
            "type": "openai",
            "wireApi": "completions",
            "baseUrl": base_url,
            "apiKey": api_key,
        }),
    });
    patch.list_upsert.push(crate::json::JsonListUpsert {
        parent: KeyPath::from("models"),
        match_field: "provider".into(),
        match_value: id.to_string(),
        entry: serde_json::json!({
            "id": model,
            "provider": id,
            "wireModel": model,
        }),
    });
    patch
}

/// ZCode：`v2/provider_config.json` 的 `config.providerConfigRules.providerRules[]`
/// 按 `providerId` upsert（对照 cc-switch `zcode_config.rs`）。
///
/// 规则形状：`{providerId, providerName, config:{group:"standard-personal",
/// access:{type:"api-key", apiKey}, personalModelIds:[], modelOrder:[],
/// api:{type:"anthropic-messages", baseUrl}}}`；同时 seed `schemaVersion=1` 与
/// `config.modelConfigRules`（ZCode 解码要求两个数组存在）。
pub fn zcode_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.seed.push((KeyPath::from("schemaVersion"), serde_json::json!(1)));
    patch.seed.push((
        KeyPath::from("config.modelConfigRules"),
        serde_json::json!({"providerModelRules": [], "manualProviderModelRules": []}),
    ));
    let model_ids = if model.is_empty() {
        Vec::new()
    } else {
        vec![model.clone()]
    };
    patch.list_upsert.push(crate::json::JsonListUpsert {
        parent: KeyPath::from("config.providerConfigRules.providerRules"),
        match_field: "providerId".into(),
        match_value: id.to_string(),
        entry: serde_json::json!({
            "providerId": id,
            "providerName": if model.is_empty() { id } else { &model },
            "config": {
                "group": "standard-personal",
                "access": {"type": "api-key", "apiKey": api_key},
                "personalModelIds": model_ids,
                "modelOrder": model_ids,
                "api": {"type": "anthropic-messages", "baseUrl": base_url},
            },
        }),
    });
    patch
}

/// Qoder：`settings.json` 的 `providers.<id>` + `model.name = "<id>/<model>"`。
///
/// 对照 cc-switch `qoder_models.rs`：provider 含 `displayName`/`protocol`/`baseUrl`/
/// `apiKey`/`model`/`models[]`；默认模型写作 `<供应商>/<模型>`。
pub fn qoder_patch(id: &str, settings_config: &Value) -> JsonPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = JsonPatch::default();
    patch.set.push((
        KeyPath(vec!["providers".into(), id.into()]),
        serde_json::json!({
            "displayName": if model.is_empty() { id } else { &model },
            "protocol": "openai-responses",
            "baseUrl": base_url,
            "apiKey": api_key,
            "model": model,
            "models": [{
                "model": model,
                "contextWindow": 128000,
                "maxOutputTokens": 8192,
            }],
        }),
    ));
    if !model.is_empty() {
        patch.set.push((
            KeyPath::from("model.name"),
            serde_json::Value::String(format!("{id}/{model}")),
        ));
    }
    patch
}

/// Dsh：`cordis.patch.yml` 顶层序列里 `id: llm-pi-ai` 条目的 `config.providers.<id>`。
///
/// 对照 cc-switch `dsh_config.rs`：provider 节点 `{displayName, baseURL, apiKeyEnv,
/// models[]}`；密钥写进 `~/.dsh/.credentials.yaml` 的 `refs.<REF>`（见
/// [`dsh_credentials_patch`]）。
pub fn dsh_provider_patch(id: &str, settings_config: &Value) -> YamlPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let key_ref = dsh_key_ref(id);
    let mut node = serde_json::json!({
        "displayName": if model.is_empty() { id } else { &model },
        "baseURL": base_url,
        "models": [{
            "id": model,
            "name": model,
            "contextWindow": 200000,
            "maxTokens": 8192,
        }],
    });
    if !api_key.is_empty() {
        node["apiKeyEnv"] = serde_json::Value::String(key_ref);
    }
    let mut patch = YamlPatch::default();
    patch.list_set.push(crate::YamlListSet {
        parent: KeyPath(Vec::new()),
        match_field: "id",
        match_value: "llm-pi-ai".into(),
        seed: serde_yaml::to_value(serde_json::json!({
            "id": "llm-pi-ai",
            "config": {"providers": {}},
        }))
        .expect("seed yaml"),
        path: KeyPath(vec!["config".into(), "providers".into(), id.into()]),
        value: serde_yaml::to_value(node).expect("node yaml"),
    });
    patch
}

/// Dsh 密钥引用名（`CC_SWITCH_DSH_<ID>`）。
pub fn dsh_key_ref(id: &str) -> String {
    format!("CC_SWITCH_DSH_{}", id.replace('-', "_").to_ascii_uppercase())
}

/// Dsh：`~/.dsh/.credentials.yaml` 的 `version: 1` + `refs.<REF>`。
pub fn dsh_credentials_patch(id: &str, settings_config: &Value) -> YamlPatch {
    let (_, api_key, _) = json_tool_fields(settings_config);
    let mut patch = YamlPatch::default();
    patch.set.push((
        KeyPath::from("version"),
        serde_yaml::Value::Number(1.into()),
    ));
    if !api_key.is_empty() {
        patch.set.push((
            KeyPath(vec!["refs".into(), dsh_key_ref(id)]),
            serde_yaml::Value::String(api_key),
        ));
    }
    patch
}

/// Hermes：`custom_providers` 列表按 `name` upsert（`base_url`/`api_key`/`model`）。
pub fn hermes_patch(id: &str, settings_config: &Value) -> YamlPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = YamlPatch::default();
    patch.list_upsert.push(YamlListUpsert {
        parent: KeyPath::from("custom_providers"),
        match_field: "name",
        match_value: id.to_string(),
        entry: serde_yaml::Value::Mapping(serde_yaml::Mapping::from_iter([
            (
                serde_yaml::Value::String("name".into()),
                serde_yaml::Value::String(id.to_string()),
            ),
            (
                serde_yaml::Value::String("base_url".into()),
                serde_yaml::Value::String(base_url),
            ),
            (
                serde_yaml::Value::String("api_key".into()),
                serde_yaml::Value::String(api_key),
            ),
            (
                serde_yaml::Value::String("model".into()),
                serde_yaml::Value::String(model),
            ),
        ])),
    });
    patch
}

/// MCode：`providers` 对象 `<id>` 写供应商（`name`/`options`/`models`）。
pub fn mcode_patch(id: &str, settings_config: &Value) -> YamlPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = YamlPatch::default();
    patch.set.push((
        KeyPath::from("providers").child(id),
        serde_yaml::Value::Mapping(serde_yaml::Mapping::from_iter([
            (
                serde_yaml::Value::String("name".into()),
                serde_yaml::Value::String(model.clone()),
            ),
            (
                serde_yaml::Value::String("options".into()),
                serde_yaml::Value::Mapping(serde_yaml::Mapping::from_iter([
                    (
                        serde_yaml::Value::String("baseURL".into()),
                        serde_yaml::Value::String(base_url),
                    ),
                    (
                        serde_yaml::Value::String("apiKey".into()),
                        serde_yaml::Value::String(api_key),
                    ),
                    (
                        serde_yaml::Value::String("setCacheKey".into()),
                        serde_yaml::Value::Bool(true),
                    ),
                ])),
            ),
            (
                serde_yaml::Value::String("models".into()),
                serde_yaml::Value::Sequence(vec![serde_yaml::Value::Mapping(
                    serde_yaml::Mapping::from_iter([
                        (
                            serde_yaml::Value::String("id".into()),
                            serde_yaml::Value::String(model.clone()),
                        ),
                        (
                            serde_yaml::Value::String("name".into()),
                            serde_yaml::Value::String(model),
                        ),
                    ]),
                )]),
            ),
        ])),
    ));
    patch
}

/// Kimi：`providers.<id>`（`provider` 内 `base_url`/`api_key`）+ `models.<model>`。
pub fn kimi_patch(id: &str, settings_config: &Value) -> TomlPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = TomlPatch::default();
    patch.set.push((
        KeyPath::from("providers").child(id),
        item_from_json(&serde_json::json!({
            "provider": {
                "type": "openai",
                "base_url": base_url,
                "api_key": api_key,
            }
        })),
    ));
    if !model.is_empty() {
        patch.set.push((
            KeyPath::from("models").child(&model),
            item_from_json(&serde_json::json!({
                "provider": id,
            })),
        ));
    }
    patch
}

/// OMP：`providers` 对象 `<id>` 写供应商（`name`/`baseUrl`/`api`/`apiKey`/`models`）。
pub fn omp_patch(id: &str, settings_config: &Value) -> YamlPatch {
    let (base_url, api_key, model) = json_tool_fields(settings_config);
    let mut patch = YamlPatch::default();
    patch.set.push((
        KeyPath::from("providers").child(id),
        serde_yaml::Value::Mapping(serde_yaml::Mapping::from_iter([
            (
                serde_yaml::Value::String("name".into()),
                serde_yaml::Value::String(model.clone()),
            ),
            (
                serde_yaml::Value::String("baseUrl".into()),
                serde_yaml::Value::String(base_url),
            ),
            (
                serde_yaml::Value::String("api".into()),
                serde_yaml::Value::String("openai-completions".into()),
            ),
            (
                serde_yaml::Value::String("apiKey".into()),
                serde_yaml::Value::String(api_key),
            ),
            (
                serde_yaml::Value::String("models".into()),
                serde_yaml::Value::Sequence(vec![serde_yaml::Value::Mapping(
                    serde_yaml::Mapping::from_iter([
                        (
                            serde_yaml::Value::String("id".into()),
                            serde_yaml::Value::String(model.clone()),
                        ),
                        (
                            serde_yaml::Value::String("name".into()),
                            serde_yaml::Value::String(model),
                        ),
                    ]),
                )]),
            ),
        ])),
    ));
    patch
}

/// 本地代理监听地址（路由模式写入 live 配置的 base URL）。
pub const ROUTING_HOST: &str = "127.0.0.1";

/// 路由模式写入的占位 key（真实 key 存在 `config.json`，不进 live 文件）。
pub const ROUTING_PLACEHOLDER_KEY: &str = "ns-switch-routing";

/// 路由模式下 Claude Code `settings.json` 补丁：
/// 把 `env.ANTHROPIC_BASE_URL` 指向本地代理，key 用占位值。
pub fn claude_routing_patch(port: u16) -> JsonPatch {
    let base = format!("http://{ROUTING_HOST}:{port}");
    JsonPatch {
        clear: vec![ClearScope {
            parent: KeyPath::from("env"),
            is_floor: floor::claude_floor_env,
        }],
        set: vec![
            (
                KeyPath::from("env").child("ANTHROPIC_BASE_URL"),
                Value::String(base),
            ),
            (
                KeyPath::from("env").child("ANTHROPIC_AUTH_TOKEN"),
                Value::String(ROUTING_PLACEHOLDER_KEY.into()),
            ),
        ],
        ..Default::default()
    }
}

/// 路由模式下 Codex `config.toml` 补丁：
/// `model_providers.ns-switch` 指向本地代理，`model_provider` 选它，
/// `auth.OPENAI_API_KEY` 用占位值。
pub fn codex_routing_patch(port: u16) -> TomlPatch {
    let base = format!("http://{ROUTING_HOST}:{port}");
    let providers = serde_json::json!({
        "ns-switch": {
            "name": "ns-switch 本地路由",
            "base_url": base,
            "wire_api": "chat",
        }
    });
    let mut patch = TomlPatch::default();
    patch.remove.push(KeyPath::from("model_providers"));
    patch.set.push((
        KeyPath::from("model_providers"),
        item_from_json(&providers),
    ));
    patch.set.push((
        KeyPath::from("model_provider"),
        item_from_json(&serde_json::json!("ns-switch")),
    ));
    patch.set.push((
        KeyPath::from("auth").child("OPENAI_API_KEY"),
        item_from_json(&serde_json::json!(ROUTING_PLACEHOLDER_KEY)),
    ));
    patch
}

/// 路由模式下 Gemini `settings.json` 补丁。
pub fn gemini_routing_settings_patch(port: u16) -> JsonPatch {
    let base = format!("http://{ROUTING_HOST}:{port}");
    JsonPatch {
        set: vec![
            (
                KeyPath::from("env").child("GEMINI_BASE_URL"),
                Value::String(base),
            ),
            (
                KeyPath::from("env").child("GEMINI_API_KEY"),
                Value::String(ROUTING_PLACEHOLDER_KEY.into()),
            ),
        ],
        ..Default::default()
    }
}

/// 路由模式下 Gemini `.env` 补丁。
pub fn gemini_routing_env_patch(port: u16) -> EnvPatch {
    let base = format!("http://{ROUTING_HOST}:{port}");
    EnvPatch {
        remove: vec![],
        set: vec![
            ("GEMINI_BASE_URL".into(), base),
            ("GEMINI_API_KEY".into(), ROUTING_PLACEHOLDER_KEY.into()),
        ],
    }
}

#[cfg(test)]
mod routing_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_routing_points_at_localhost() {
        let patch = claude_routing_patch(8899);
        let mut doc = json!({"env": {"ANTHROPIC_BASE_URL": "https://old", "PATH": "/usr/bin"}});
        patch.apply_to(std::path::Path::new("x"), &mut doc).unwrap();
        assert_eq!(doc["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8899");
        assert_eq!(doc["env"]["ANTHROPIC_AUTH_TOKEN"], "ns-switch-routing");
        // 非地板键保留
        assert_eq!(doc["env"]["PATH"], "/usr/bin");
    }

    #[test]
    fn codex_routing_selects_ns_switch_provider() {
        let patch = codex_routing_patch(8900);
        let mut doc = crate::toml::parse(
            std::path::Path::new("x"),
            Some(b"model = \"gpt-4o\"\nmodel_provider = \"openai\"\n[auth]\nOPENAI_API_KEY = \"k\"\n"),
        )
        .unwrap()
        .0;
        patch.apply_to(std::path::Path::new("x"), &mut doc).unwrap();
        let text = doc.to_string();
        assert!(text.contains("model_provider = \"ns-switch\""));
        assert!(text.contains("base_url = \"http://127.0.0.1:8900\""));
        assert!(text.contains("OPENAI_API_KEY = \"ns-switch-routing\""));
        assert!(text.contains("[model_providers.ns-switch]"));
    }

    #[test]
    fn gemini_routing_sets_env_and_settings() {
        let patch = gemini_routing_settings_patch(8901);
        let mut doc = json!({"env": {"GEMINI_BASE_URL": "https://old", "GEMINI_API_KEY": "k"}});
        patch.apply_to(std::path::Path::new("x"), &mut doc).unwrap();
        assert_eq!(doc["env"]["GEMINI_BASE_URL"], "http://127.0.0.1:8901");
        assert_eq!(doc["env"]["GEMINI_API_KEY"], "ns-switch-routing");

        let env = gemini_routing_env_patch(8901);
        assert_eq!(env.set[0], ("GEMINI_BASE_URL".into(), "http://127.0.0.1:8901".into()));
        assert_eq!(env.set[1].0, "GEMINI_API_KEY");
        assert_eq!(env.set[1].1, "ns-switch-routing");
    }

    #[test]
    fn grok_patch_writes_model_table_and_default() {
        let cfg = json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.grok.example.com",
                "ANTHROPIC_AUTH_TOKEN": "sk-grok",
                "ANTHROPIC_MODEL": "grok-4.5",
            }
        });
        let patch = grok_patch("grok-test", &cfg);
        let (mut doc, _) = crate::toml::parse(
            std::path::Path::new("x"),
            Some(b"[models]\ndefault = \"old\"\n[model.old]\nbase_url = \"https://old\"\n"),
        )
        .unwrap();
        patch.apply_to(std::path::Path::new("x"), &mut doc).unwrap();
        let text = doc.to_string();
        assert!(text.contains("[model.grok-test]"), "写入模型段: {text}");
        assert!(text.contains("base_url = \"https://api.grok.example.com\""));
        assert!(text.contains("api_key = \"sk-grok\""));
        assert!(text.contains("model = \"grok-4.5\""));
        assert!(text.contains("default = \"grok-test\""), "默认模型指向新段");
        assert!(!text.contains("[model.old]"), "旧供应商段被清掉");
    }

    #[test]
    fn grok_patch_keeps_user_tables() {
        let cfg = json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.grok.example.com",
                "ANTHROPIC_AUTH_TOKEN": "sk-grok",
                "ANTHROPIC_MODEL": "grok-4.5",
            }
        });
        let patch = grok_patch("grok-test", &cfg);
        let (mut doc, _) = crate::toml::parse(
            std::path::Path::new("x"),
            Some(b"[ui]\nsimple_mode = true\n[models]\ndefault = \"old\"\n"),
        )
        .unwrap();
        patch.apply_to(std::path::Path::new("x"), &mut doc).unwrap();
        let text = doc.to_string();
        assert!(text.contains("simple_mode = true"), "用户自有段保留: {text}");
        assert!(text.contains("default = \"grok-test\""));
    }

    #[test]
    fn grok_routing_points_at_localhost() {
        let patch = grok_routing_patch("grok-routing", 8902);
        let (mut doc, _) = crate::toml::parse(
            std::path::Path::new("x"),
            Some(b"[models]\ndefault = \"old\"\n"),
        )
        .unwrap();
        patch.apply_to(std::path::Path::new("x"), &mut doc).unwrap();
        let text = doc.to_string();
        assert!(text.contains("base_url = \"http://127.0.0.1:8902\""));
        assert!(text.contains("api_key = \"ns-switch-routing\""));
        assert!(text.contains("default = \"grok-routing\""));
    }
}
