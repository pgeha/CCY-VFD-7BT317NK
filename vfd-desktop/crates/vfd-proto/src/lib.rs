use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

pub const DEFAULT_DESKTOP_UDP: &str = "127.0.0.1:47890";
pub const DEFAULT_DEVICE_UDP: &str = "192.168.6.173:4210";
pub const DEFAULT_DEVICE_HTTP: &str = "http://192.168.6.173";
pub const DEFAULT_SERIAL_PORT: &str = "COM8";

/// 统一发送给 ESP8266 固件的 JSON 命令（UDP 4210 / USB 串口 / HTTP /api/cmd 完全同构）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
pub enum VfdCommand {
    Ping,
    Clear,
    Brightness {
        val: u8,
    },
    Power {
        val: u8,
    },
    Page {
        val: u8,
    },
    Display {
        text: String,
        #[serde(default)]
        colons: u8,
        #[serde(default)]
        icons: u32,
        #[serde(default)]
        g6: u8,
        #[serde(rename = "g6Mask", default)]
        g6_mask: u8,
        #[serde(default = "default_led_unchanged")]
        led: i8,
        #[serde(default = "default_display_ttl")]
        ttl: u32,
    },
    Agent {
        src: String,
        sid: String,
        st: String,
        #[serde(default)]
        dt: String,
        #[serde(default)]
        ttl: u32,
    },
}

fn default_led_unchanged() -> i8 {
    -1
}

fn default_display_ttl() -> u32 {
    15
}

/// 固件 `/api/info` 及 `ping` 返回的设备状态
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub fw: String,
    #[serde(default)]
    pub chip_id: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub rssi: i32,
    #[serde(default)]
    pub brightness: u8,
    #[serde(default)]
    pub power: bool,
    #[serde(default)]
    pub page: u8,
    #[serde(default)]
    pub r#override: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub agents: u8,
    #[serde(default)]
    pub heap: u32,
    #[serde(default)]
    pub sessions: Vec<DeviceSession>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceSession {
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub sid: String,
    #[serde(default)]
    pub st: String,
    #[serde(default)]
    pub dt: String,
}

/// 固件 V3 WebServer `/get-setting` & `/save-setting` 持久化配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VfdSettings {
    #[serde(default = "default_true")]
    pub anno_open: bool,
    #[serde(default)]
    pub rgb_open: bool,
    #[serde(default = "default_rgb_style")]
    pub rgb_style: u8,
    #[serde(default = "default_rgb_brightness")]
    pub rgb_brightness: u8,
    #[serde(default = "default_long_text")]
    pub custom_long_text: String,
    #[serde(default = "default_long_frame")]
    pub custom_long_text_frame: u8,
    #[serde(default)]
    pub auto_power: bool,
    #[serde(default)]
    pub auto_power_open_time: String,
    #[serde(default)]
    pub auto_power_close_time: String,
    #[serde(default)]
    pub auto_power_enable_days: Vec<u8>,
    #[serde(default)]
    pub alarm_clock: bool,
    #[serde(default)]
    pub alarm_clock_time: String,
    #[serde(default)]
    pub alarm_clock_enable_days: Vec<u8>,
    #[serde(default)]
    pub countdown: bool,
    #[serde(default)]
    pub countdown_time: String,
}

fn default_true() -> bool {
    true
}
fn default_rgb_style() -> u8 {
    2
}
fn default_rgb_brightness() -> u8 {
    128
}
fn default_long_text() -> String {
    "Hello VFD".to_string()
}
fn default_long_frame() -> u8 {
    210
}

impl Default for VfdSettings {
    fn default() -> Self {
        Self {
            anno_open: true,
            rgb_open: false,
            rgb_style: 2,
            rgb_brightness: 128,
            custom_long_text: "Hello VFD".to_string(),
            custom_long_text_frame: 210,
            auto_power: false,
            auto_power_open_time: String::new(),
            auto_power_close_time: String::new(),
            auto_power_enable_days: vec![0; 7],
            alarm_clock: false,
            alarm_clock_time: String::new(),
            alarm_clock_enable_days: vec![0; 7],
            countdown: false,
            countdown_time: String::new(),
        }
    }
}

/// 跨 Harness 统一事件（由 vfd-emit 发给 vfd-desktop 桌面中枢，亦可直接降级转 VfdCommand::Agent 发给硬件）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessEvent {
    /// 3 字符来源标识：AGY / CDX / DSH / CLD
    pub src: String,
    /// 会话 ID（完整 ID，发给固件时自动截断至 16 字符）
    pub sid: String,
    /// 标准化状态：START / THINK / TOOL / WAIT / ERR / DONE / IDLE
    pub st: String,
    /// 2 字符细化代码：SH / ED / RD / WB / AG / TL / WT / BG
    #[serde(default)]
    pub dt: String,
    /// 超时自动清理秒数
    #[serde(default)]
    pub ttl: u32,
    /// 可选：原始工具名（仅用于 GPUI 桌面总览）
    #[serde(default)]
    pub tool_name: String,
    /// 可选：工作区目录名（仅用于 GPUI 桌面总览）
    #[serde(default)]
    pub workspace: String,
    /// 可选：人类可读简述（仅用于 GPUI 桌面总览）
    #[serde(default)]
    pub summary: String,
}

impl HarnessEvent {
    pub fn to_firmware_cmd(&self) -> VfdCommand {
        let sid_short: String = self.sid.chars().take(16).collect();
        let src_norm: String = self
            .src
            .trim()
            .to_uppercase()
            .chars()
            .take(3)
            .collect();
        let dt_norm: String = self
            .dt
            .trim()
            .to_uppercase()
            .chars()
            .take(2)
            .collect();
        VfdCommand::Agent {
            src: if src_norm.is_empty() {
                "AGY".to_string()
            } else {
                src_norm
            },
            sid: if sid_short.is_empty() {
                "default".to_string()
            } else {
                sid_short
            },
            st: self.st.to_uppercase(),
            dt: dt_norm,
            ttl: self.ttl,
        }
    }
}

/// 共享本地配置（~/.config/vfd-link/config.json）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkConfig {
    #[serde(default = "default_desktop_udp")]
    pub desktop_udp: String,
    #[serde(default = "default_device_udp")]
    pub device_udp: String,
    #[serde(default = "default_device_http")]
    pub device_http: String,
    #[serde(default = "default_serial_port")]
    pub serial_port: String,
    #[serde(default = "default_true")]
    pub direct_fallback: bool,
    /// 当前选中连接的 Harness: "AGY" | "CDX" | "DSH" | "CLD" | "ALL"
    #[serde(default = "default_selected_harness")]
    pub selected_harness: String,
    /// 点击关闭窗口时自动隐藏到系统托盘后台运行
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
}

fn default_selected_harness() -> String {
    "AGY".to_string()
}

fn default_desktop_udp() -> String {
    DEFAULT_DESKTOP_UDP.to_string()
}
fn default_device_udp() -> String {
    DEFAULT_DEVICE_UDP.to_string()
}
fn default_device_http() -> String {
    DEFAULT_DEVICE_HTTP.to_string()
}
fn default_serial_port() -> String {
    DEFAULT_SERIAL_PORT.to_string()
}

impl Default for LinkConfig {
    fn default() -> Self {
        Self {
            desktop_udp: DEFAULT_DESKTOP_UDP.to_string(),
            device_udp: DEFAULT_DEVICE_UDP.to_string(),
            device_http: DEFAULT_DEVICE_HTTP.to_string(),
            serial_port: DEFAULT_SERIAL_PORT.to_string(),
            direct_fallback: true,
            selected_harness: default_selected_harness(),
            close_to_tray: true,
        }
    }
}

impl LinkConfig {
    /// 判断指定 Harness 来源是否匹配当前选中的连接目标
    pub fn accepts_harness(&self, src: &str) -> bool {
        let sel = self.selected_harness.trim().to_uppercase();
        sel.is_empty() || sel == "ALL" || sel == src.trim().to_uppercase()
    }
    pub fn config_path() -> Option<PathBuf> {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(home).join(".config").join("vfd-link").join("config.json"))
    }

    pub fn load() -> Self {
        let mut cfg = Self::config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default();

        if let Ok(v) = std::env::var("VFD_DESKTOP_UDP") {
            if !v.trim().is_empty() {
                cfg.desktop_udp = v.trim().to_string();
            }
        }
        if let Ok(v) = std::env::var("VFD_DEVICE_UDP") {
            if !v.trim().is_empty() {
                cfg.device_udp = v.trim().to_string();
            }
        }
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(path) = Self::config_path() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let text = serde_json::to_string_pretty(self)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            std::fs::write(path, text)?;
        }
        Ok(())
    }
}

/// 将标准状态与细化代码转换为 VFD 纯 6 位状态文案（不带 Harness 名称）
pub fn format_status_text_6(st: &str, dt: &str) -> &'static str {
    match st.to_ascii_uppercase().as_str() {
        "WAIT" | "ASK" => "WAIT! ",
        "ERR" | "ERROR" => "ERROR!",
        "START" => "START ",
        "DONE" | "OK" => "DONE! ",
        "TOOL" => match dt.to_ascii_uppercase().as_str() {
            "SH" => "SHELL ",
            "ED" => "CODING",
            "RD" => "READ  ",
            "WB" => "BROWSE",
            "AG" => "AGENT ",
            "BG" => "BG RUN",
            _ => "WORK  ",
        },
        _ => {
            if dt.eq_ignore_ascii_case("BG") {
                "BG RUN"
            } else {
                "THINK."
            }
        }
    }
}

/// 将任意工具名归类为 VFD 可显示的 2 字符代码
pub fn map_tool_to_detail(tool_name: &str) -> &'static str {
    let t = tool_name.to_ascii_lowercase();
    if t.contains("command") || t.contains("shell") || t.contains("bash") || t.contains("exec") || t.contains("terminal") {
        "SH"
    } else if t.contains("edit") || t.contains("write") || t.contains("patch") || t.contains("replace") || t.contains("apply") {
        "ED"
    } else if t.contains("read") || t.contains("view") || t.contains("grep") || t.contains("find") || t.contains("list") || t.contains("glob") {
        "RD"
    } else if t.contains("web") || t.contains("browser") || t.contains("fetch") || t.contains("search") || t.contains("http") {
        "WB"
    } else if t.contains("subagent") || t.contains("agent") || t.contains("swarm") || t.contains("workflow") || t.contains("task") {
        "AG"
    } else {
        "TL"
    }
}

fn path_basename(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(&['/', '\\'][..]);
    trimmed
        .rsplit(&['/', '\\'][..])
        .next()
        .unwrap_or("")
        .to_string()
}

fn extract_workspace(v: &Value) -> String {
    if let Some(cwd) = v.get("cwd").and_then(Value::as_str) {
        if !cwd.is_empty() {
            return path_basename(cwd);
        }
    }
    if let Some(arr) = v.get("workspacePaths").and_then(Value::as_array) {
        if let Some(first) = arr.first().and_then(Value::as_str) {
            return path_basename(first);
        }
    }
    String::new()
}

/// 解析 Antigravity `hooks.json` 传入的 stdin JSON
pub fn parse_antigravity_hook(v: &Value, event_override: Option<&str>) -> Option<HarnessEvent> {
    let hook_event = event_override
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("hookEventName").and_then(Value::as_str))?;

    let sid = v
        .get("conversationId")
        .and_then(Value::as_str)
        .unwrap_or("agy")
        .to_string();
    let workspace = extract_workspace(v);
    let last_input = v
        .get("lastUserInput")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(48)
        .collect::<String>();

    let (st, dt, ttl, tool_name, summary) = match hook_event {
        "SessionStart" => (
            "START".to_string(),
            "HI".to_string(),
            10,
            String::new(),
            "Session started".to_string(),
        ),
        "PreInvocation" => (
            "THINK".to_string(),
            "RN".to_string(),
            60,
            String::new(),
            if last_input.is_empty() {
                "Thinking...".to_string()
            } else {
                last_input
            },
        ),
        "PreToolUse" => {
            let tname = v
                .pointer("/toolCall/name")
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_string();
            let code = map_tool_to_detail(&tname).to_string();
            (
                "TOOL".to_string(),
                code,
                60,
                tname.clone(),
                format!("Running {tname}"),
            )
        }
        "PostToolUse" => {
            let tname = v
                .pointer("/toolCall/name")
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_string();
            let err = v.get("error").and_then(Value::as_str).unwrap_or("");
            if !err.is_empty() {
                (
                    "ERR".to_string(),
                    "ER".to_string(),
                    8,
                    tname.clone(),
                    format!("{tname} error"),
                )
            } else {
                let code = map_tool_to_detail(&tname).to_string();
                (
                    "TOOL".to_string(),
                    code,
                    45,
                    tname.clone(),
                    format!("Finished {tname}"),
                )
            }
        }
        "PostInvocation" => (
            "THINK".to_string(),
            "RN".to_string(),
            45,
            String::new(),
            "Processing step...".to_string(),
        ),
        "Stop" => {
            let reason = v
                .get("terminationReason")
                .and_then(Value::as_str)
                .unwrap_or("NO_TOOL_CALL");
            let err = v.get("error").and_then(Value::as_str).unwrap_or("");
            let fully_idle = v
                .get("fullyIdle")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if reason == "ERROR" || !err.is_empty() {
                (
                    "ERR".to_string(),
                    "ER".to_string(),
                    10,
                    String::new(),
                    format!("Stopped: {reason}"),
                )
            } else if !fully_idle {
                (
                    "THINK".to_string(),
                    "BG".to_string(),
                    60,
                    String::new(),
                    "Background task running".to_string(),
                )
            } else {
                (
                    "DONE".to_string(),
                    "OK".to_string(),
                    5,
                    String::new(),
                    "Turn completed".to_string(),
                )
            }
        }
        _ => return None,
    };

    Some(HarnessEvent {
        src: "AGY".to_string(),
        sid,
        st,
        dt,
        ttl,
        tool_name,
        workspace,
        summary,
    })
}

/// 解析 OpenAI Codex CLI (`hooks` & `notify`) 传入的 JSON
pub fn parse_codex_hook(v: &Value, event_override: Option<&str>) -> Option<HarnessEvent> {
    let ev = event_override
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("hook_event_name").and_then(Value::as_str))
        .or_else(|| v.get("hookEventName").and_then(Value::as_str))
        .or_else(|| v.get("event").and_then(Value::as_str))
        .or_else(|| v.get("type").and_then(Value::as_str))
        .unwrap_or("Stop");

    let sid = v
        .get("thread-id")
        .or_else(|| v.get("thread_id"))
        .or_else(|| v.get("session_id"))
        .or_else(|| v.get("conversationId"))
        .and_then(Value::as_str)
        .unwrap_or("codex")
        .to_string();
    let workspace = extract_workspace(v);
    let tname = v
        .get("tool_name")
        .or_else(|| v.pointer("/toolCall/name"))
        .or_else(|| v.get("tool"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let (st, dt, ttl, summary) = match ev {
        "SessionStart" => ("START", "HI", 10, "Codex session started".to_string()),
        "UserPromptSubmit" | "PreInvocation" => ("THINK", "RN", 60, "Codex thinking...".to_string()),
        "PreToolUse" | "PostToolUse" => {
            let err = v.get("error").and_then(Value::as_str).unwrap_or("");
            if !err.is_empty() {
                ("ERR", "ER", 10, format!("Tool error: {tname}"))
            } else {
                ("TOOL", map_tool_to_detail(&tname), 60, format!("Codex tool: {tname}"))
            }
        }
        "PermissionRequest" | "Notification" | "ApprovalRequest" => {
            ("WAIT", "WT", 120, "Waiting for approval".to_string())
        }
        "agent-turn-complete" | "Stop" => ("DONE", "OK", 5, "Codex turn completed".to_string()),
        _ => ("THINK", "RN", 45, format!("Codex: {ev}")),
    };

    Some(HarnessEvent {
        src: "CDX".to_string(),
        sid,
        st: st.to_string(),
        dt: dt.to_string(),
        ttl,
        tool_name: tname,
        workspace,
        summary,
    })
}

/// 解析 DeepSeek Harness (DSH) 及通用 Claude-Code 兼容 Hook JSON
pub fn parse_dsh_hook(v: &Value, event_override: Option<&str>, src_tag: &str) -> Option<HarnessEvent> {
    let ev = event_override
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("hook_event_name").and_then(Value::as_str))
        .or_else(|| v.get("hookEventName").and_then(Value::as_str))
        .or_else(|| v.get("event").and_then(Value::as_str))
        .or_else(|| v.get("type").and_then(Value::as_str))
        .unwrap_or("THINK");

    let sid = v
        .get("session_id")
        .or_else(|| v.get("sessionId"))
        .or_else(|| v.get("conversationId"))
        .or_else(|| v.get("id"))
        .and_then(Value::as_str)
        .unwrap_or(src_tag)
        .to_string();
    let workspace = extract_workspace(v);
    let tname = v
        .get("tool_name")
        .or_else(|| v.get("toolName"))
        .or_else(|| v.pointer("/toolCall/name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let ev_lower = ev.to_ascii_lowercase();
    let (st, dt, ttl, summary) = if ev_lower.contains("permission") || ev_lower.contains("approval") || ev_lower.contains("wait") || ev_lower.contains("ask") {
        ("WAIT", "WT", 120, "Waiting for input".to_string())
    } else if ev_lower.contains("error") || ev_lower.contains("fail") {
        ("ERR", "ER", 10, "Error occurred".to_string())
    } else if ev_lower.contains("stop") || ev_lower.contains("complete") || ev_lower.contains("done") {
        ("DONE", "OK", 5, "Completed".to_string())
    } else if ev_lower.contains("idle") || ev_lower.contains("end") {
        ("IDLE", "", 0, "Idle".to_string())
    } else if ev_lower.contains("start") {
        ("START", "HI", 10, "Session started".to_string())
    } else if ev_lower.contains("tool") || !tname.is_empty() {
        ("TOOL", map_tool_to_detail(&tname), 60, format!("Tool: {tname}"))
    } else {
        ("THINK", "RN", 60, format!("Event: {ev}"))
    };

    Some(HarnessEvent {
        src: src_tag.to_uppercase(),
        sid,
        st: st.to_string(),
        dt: dt.to_string(),
        ttl,
        tool_name: tname,
        workspace,
        summary,
    })
}
