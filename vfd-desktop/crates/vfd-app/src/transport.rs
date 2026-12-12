use crate::vfd_canvas::VfdPreviewState;
use crate::vfd_font::{G6_ALL_MATRIX, G6_ANNO_FRAMES, ICON_CLOCK, ICON_REC, ICON_WIFI};
use serialport::SerialPort;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::UdpSocket;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use vfd_proto::{
    DeviceInfo, HarnessEvent, LinkConfig, VfdCommand, VfdSettings, format_status_text_6,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMode {
    WifiUdp,
    UsbSerial,
}

#[derive(Debug, Clone)]
pub struct LiveSession {
    pub event: HarnessEvent,
    pub updated_at: Instant,
    /// None 表示持续保持直到完成(DONE)/空闲(IDLE)/手动恢复时钟
    pub expires_at: Option<Instant>,
}

#[derive(Debug, Clone)]
pub struct DisplayOverrideLocal {
    pub text: String,
    pub colons: u8,
    pub icon_mask: u32,
    pub g6_mode: u8,
    pub g6_mask: u8,
    pub led_on: bool,
    pub expires_at: Instant,
}

pub struct HubState {
    pub config: LinkConfig,
    pub transport_mode: TransportMode,
    pub connected: bool,
    pub serial_open: bool,
    pub hub_listening: bool,
    pub device_info: Option<DeviceInfo>,
    pub v3_settings: VfdSettings,
    pub available_ports: Vec<String>,
    pub sessions: HashMap<String, LiveSession>,
    pub local_override: Option<DisplayOverrideLocal>,
    pub preview: VfdPreviewState,
    pub logs: VecDeque<String>,
    pub last_error: Option<String>,
    pub g6_frame: usize,
    pub blink_phase: bool,
    pub tick_count: u64,
    pub rotate_idx: usize,
}

impl HubState {
    pub fn new(config: LinkConfig) -> Self {
        Self {
            config,
            transport_mode: TransportMode::WifiUdp,
            connected: false,
            serial_open: false,
            hub_listening: false,
            device_info: None,
            v3_settings: VfdSettings::default(),
            available_ports: list_serial_ports(),
            sessions: HashMap::new(),
            local_override: None,
            preview: VfdPreviewState::default(),
            logs: VecDeque::with_capacity(60),
            last_error: None,
            g6_frame: 0,
            blink_phase: false,
            tick_count: 0,
            rotate_idx: 0,
        }
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        if self.logs.len() >= 40 {
            self.logs.pop_front();
        }
        self.logs.push_back(msg.into());
    }

    pub fn upsert_session(&mut self, ev: HarnessEvent) {
        let key = format!("{}:{}", ev.src.to_uppercase(), ev.sid);
        let st = ev.st.to_uppercase();
        if st == "IDLE" || st == "STOP" {
            self.sessions.remove(&key);
            return;
        }
        let ttl = if ev.ttl > 0 {
            ev.ttl.min(3600)
        } else if st == "DONE" {
            5
        } else {
            0
        };
        let now = Instant::now();
        let expires_at = if ttl == 0 {
            None
        } else {
            Some(now + Duration::from_secs(ttl as u64))
        };
        self.sessions.insert(
            key,
            LiveSession {
                event: ev,
                updated_at: now,
                expires_at,
            },
        );
    }

    pub fn prune_and_update_preview(&mut self) {
        let now = Instant::now();
        self.sessions
            .retain(|_, s| s.expires_at.map(|t| t > now).unwrap_or(true));
        if let Some(ov) = &self.local_override {
            if ov.expires_at <= now {
                self.local_override = None;
            }
        }

        self.tick_count = self.tick_count.wrapping_add(1);
        self.g6_frame = (self.g6_frame + 1) % G6_ANNO_FRAMES.len();
        self.blink_phase = !self.blink_phase; // 250ms 快闪
        let rec_blink_phase = (self.tick_count / 2) % 2 == 0; // 500ms 间隔闪烁

        let wifi_icon = if self.connected || self.transport_mode == TransportMode::WifiUdp {
            ICON_WIFI
        } else {
            0
        };

        // 1. 手动覆盖预览
        if let Some(ov) = &self.local_override {
            self.preview.text = ov.text.clone();
            self.preview.colons = ov.colons;
            self.preview.icon_mask = ov.icon_mask
                | wifi_icon
                | if ov.g6_mode == 1 {
                    G6_ANNO_FRAMES[self.g6_frame]
                } else if ov.g6_mode == 2 {
                    (ov.g6_mask as u32) << 16
                } else {
                    0
                };
            self.preview.led_on = ov.led_on;
            self.preview.mode_label = "DIRECT OVERRIDE".to_string();
            return;
        }

        // 2. 多 Harness 会话优先级预览（与固件完全一致）
        if !self.sessions.is_empty() {
            let mut list: Vec<&LiveSession> = self.sessions.values().collect();
            list.sort_by_key(|s| s.event.src.clone());

            let wait = list.iter().find(|s| s.event.st == "WAIT");
            let err = list.iter().find(|s| s.event.st == "ERR");
            let running: Vec<&&LiveSession> = list
                .iter()
                .filter(|s| matches!(s.event.st.as_str(), "TOOL" | "THINK" | "START"))
                .collect();
            let done = list.iter().find(|s| s.event.st == "DONE");

            let chosen = if let Some(s) = wait {
                Some(*s)
            } else if let Some(s) = err {
                Some(*s)
            } else if !running.is_empty() {
                if running.len() > 1 && self.g6_frame == 0 {
                    self.rotate_idx = (self.rotate_idx + 1) % running.len();
                }
                Some(*running[self.rotate_idx % running.len()])
            } else {
                done.copied()
            };

            if let Some(s) = chosen {
                let status_text = format_status_text_6(&s.event.st, &s.event.dt).to_string();
                let rec_on = if rec_blink_phase { ICON_REC } else { 0 };
                let icon = match s.event.st.as_str() {
                    "WAIT" => {
                        wifi_icon
                            | if self.blink_phase {
                                ICON_REC | G6_ALL_MATRIX
                            } else {
                                0
                            }
                    }
                    "ERR" => wifi_icon | rec_on,
                    "DONE" => wifi_icon,
                    _ => wifi_icon | rec_on | G6_ANNO_FRAMES[self.g6_frame],
                };
                self.preview.text = status_text;
                self.preview.colons = if running.len() > 1
                    && matches!(s.event.st.as_str(), "TOOL" | "THINK" | "START")
                {
                    0x01
                } else {
                    0
                };
                self.preview.icon_mask = icon;
                self.preview.led_on = false; // 运行 AI 任务时 LED15 保持熄灭
                self.preview.mode_label = format!("STATUS · {}", s.event.st);
                return;
            }
        }

        // 3. 空闲态显示本地当前时钟模拟
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // UTC+8 本地时间
        let local_secs = secs + 8 * 3600;
        let hh = (local_secs / 3600) % 24;
        let mm = (local_secs / 60) % 60;
        let ss = local_secs % 60;
        self.preview.text = format!("{hh:02}{mm:02}{ss:02}");
        self.preview.colons = if ss % 2 == 0 { 0x03 } else { 0x00 };
        self.preview.icon_mask = ICON_CLOCK
            | wifi_icon
            | if self.v3_settings.anno_open {
                G6_ANNO_FRAMES[self.g6_frame]
            } else {
                0
            };
        self.preview.led_on = self.v3_settings.rgb_open;
        self.preview.mode_label = "CLOCK IDLE".to_string();
    }
}

pub enum WorkerCmd {
    SendCmd(VfdCommand),
    Ping,
    SetTransport(TransportMode),
    SetSelectedHarness(String),
    SetCloseToTray(bool),
    UpdateConfig(LinkConfig),
    RefreshPorts,
    FetchV3Settings,
    SaveV3Settings(VfdSettings),
    SimulateEvent(HarnessEvent),
}

pub fn list_serial_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default()
}

pub struct VfdHubHandle {
    pub state: Arc<Mutex<HubState>>,
    pub tx: Sender<WorkerCmd>,
}

impl VfdHubHandle {
    pub fn start() -> Self {
        let cfg = LinkConfig::load();
        let state = Arc::new(Mutex::new(HubState::new(cfg.clone())));
        let (tx, rx) = mpsc::channel::<WorkerCmd>();

        // 线程 1：监听本机多 Harness UDP 事件总线（127.0.0.1:47890）
        {
            let state_hub = Arc::clone(&state);
            let tx_hub = tx.clone();
            let listen_addr = cfg.desktop_udp.clone();
            thread::spawn(move || {
                run_harness_udp_hub(listen_addr, state_hub, tx_hub);
            });
        }

        // 线程 2：硬件通信 Worker（USB 串口 / Wi-Fi UDP / HTTP V3 配置）
        {
            let state_hw = Arc::clone(&state);
            thread::spawn(move || {
                run_hardware_worker(rx, state_hw);
            });
        }

        // 启动后自动 Ping 一次并拉取 V3 配置
        let _ = tx.send(WorkerCmd::Ping);
        let _ = tx.send(WorkerCmd::FetchV3Settings);

        Self { state, tx }
    }

    pub fn send(&self, cmd: WorkerCmd) {
        let _ = self.tx.send(cmd);
    }
}

fn run_harness_udp_hub(addr: String, state: Arc<Mutex<HubState>>, tx: Sender<WorkerCmd>) {
    let sock = match UdpSocket::bind(&addr) {
        Ok(s) => {
            if let Ok(mut st) = state.lock() {
                st.hub_listening = true;
                st.push_log(format!("Hub listening on udp://{addr}"));
            }
            s
        }
        Err(e) => {
            if let Ok(mut st) = state.lock() {
                st.hub_listening = false;
                st.push_log(format!("Hub bind failed ({addr}): {e}"));
            }
            return;
        }
    };

    let mut buf = [0u8; 2048];
    loop {
        if let Ok((n, peer)) = sock.recv_from(&mut buf) {
            // 立刻回发 OK 给 vfd-emit（< 1ms），避免重复直推
            let _ = sock.send_to(b"OK", peer);

            if let Ok(ev) = serde_json::from_slice::<HarnessEvent>(&buf[..n]) {
                let accepted = state
                    .lock()
                    .map(|st| st.config.accepts_harness(&ev.src))
                    .unwrap_or(true);
                if !accepted {
                    continue;
                }
                let fw_cmd = ev.to_firmware_cmd();
                if let Ok(mut st) = state.lock() {
                    let display_txt = format_status_text_6(&ev.st, &ev.dt).trim();
                    st.push_log(format!("状态更新: {display_txt} ({})", ev.summary));
                    st.upsert_session(ev);
                }
                let _ = tx.send(WorkerCmd::SendCmd(fw_cmd));
            } else if let Ok(vfd_cmd) = serde_json::from_slice::<VfdCommand>(&buf[..n]) {
                // 允许本地联动客户端（如 DeejNG GPUI）复用 vfd-desktop 通道并同步 1:1 虚拟荧光管预览
                if let Ok(mut st) = state.lock() {
                    match &vfd_cmd {
                        VfdCommand::Display { text, .. } => {
                            st.push_log(format!("联动推送 (DeejNG): \"{}\"", text.trim()));
                        }
                        VfdCommand::Clear => {
                            st.push_log("联动推送 (DeejNG): 恢复时钟");
                        }
                        VfdCommand::Brightness { val } => {
                            st.push_log(format!("联动推送 (DeejNG): 亮度 {val}/7"));
                        }
                        VfdCommand::Ping => {
                            // 仅用于客户端探测中枢在线，无需再转发给硬件
                            continue;
                        }
                        _ => {}
                    }
                }
                let _ = tx.send(WorkerCmd::SendCmd(vfd_cmd));
            }
        }
    }
}

fn open_serial_no_reset(port_name: &str) -> Result<Box<dyn SerialPort>, String> {
    let mut port = serialport::new(port_name, 115_200)
        .timeout(Duration::from_millis(600))
        .open()
        .map_err(|e| format!("打开 {port_name} 失败: {e}"))?;
    let _ = port.write_data_terminal_ready(false);
    let _ = port.write_request_to_send(false);
    Ok(port)
}

fn send_via_udp(addr: &str, payload: &[u8], wait_reply: bool) -> Result<Option<String>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(700)))
        .map_err(|e| e.to_string())?;
    sock.send_to(payload, addr)
        .map_err(|e| format!("UDP 发送失败 ({addr}): {e}"))?;
    if !wait_reply {
        return Ok(None);
    }
    let mut buf = [0u8; 1024];
    match sock.recv(&mut buf) {
        Ok(n) => Ok(Some(String::from_utf8_lossy(&buf[..n]).to_string())),
        Err(e) => Err(format!("UDP 无响应 ({addr}): {e}")),
    }
}

fn send_via_serial(
    port: &mut Box<dyn SerialPort>,
    payload: &str,
    wait_reply: bool,
) -> Result<Option<String>, String> {
    let line = format!("{payload}\n");
    port.write_all(line.as_bytes())
        .map_err(|e| format!("串口写入失败: {e}"))?;
    let _ = port.flush();
    if !wait_reply {
        return Ok(None);
    }
    let mut reader = BufReader::new(port.try_clone().map_err(|e| e.to_string())?);
    for _ in 0..6 {
        let mut s = String::new();
        match reader.read_line(&mut s) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = s.trim();
                if let Some(json_part) = trimmed.strip_prefix("@VFD ") {
                    return Ok(Some(json_part.to_string()));
                }
            }
            Err(_) => break,
        }
    }
    Err("串口未收到 @VFD 响应".to_string())
}

fn run_hardware_worker(rx: Receiver<WorkerCmd>, state: Arc<Mutex<HubState>>) {
    let mut serial_port: Option<Box<dyn SerialPort>> = None;

    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(cmd) => match cmd {
                WorkerCmd::RefreshPorts => {
                    let ports = list_serial_ports();
                    if let Ok(mut st) = state.lock() {
                        st.available_ports = ports;
                    }
                }
                WorkerCmd::UpdateConfig(new_cfg) => {
                    let _ = new_cfg.save();
                    serial_port = None;
                    if let Ok(mut st) = state.lock() {
                        st.config = new_cfg;
                        st.serial_open = false;
                        st.push_log("已保存连接配置 (~/.config/vfd-link/config.json)");
                    }
                }
                WorkerCmd::SetTransport(mode) => {
                    if mode == TransportMode::WifiUdp {
                        serial_port = None;
                    }
                    if let Ok(mut st) = state.lock() {
                        st.transport_mode = mode;
                        st.serial_open = serial_port.is_some();
                        st.push_log(format!(
                            "切换通道: {}",
                            if mode == TransportMode::UsbSerial {
                                "USB 串口"
                            } else {
                                "Wi-Fi UDP"
                            }
                        ));
                    }
                }
                WorkerCmd::SetSelectedHarness(code) => {
                    if let Ok(mut st) = state.lock() {
                        st.config.selected_harness = code.clone();
                        let _ = st.config.save();
                        st.sessions.clear();
                        st.push_log(format!("已切换连接的 Harness: {code}"));
                    }
                    send_command_now(&state, &mut serial_port, &VfdCommand::Clear, false);
                }
                WorkerCmd::SetCloseToTray(enabled) => {
                    if let Ok(mut st) = state.lock() {
                        st.config.close_to_tray = enabled;
                        let _ = st.config.save();
                        st.push_log(if enabled {
                            "已开启：关闭窗口时隐藏到后台托盘"
                        } else {
                            "已关闭：点击关闭将直接退出程序"
                        });
                    }
                }
                WorkerCmd::SimulateEvent(ev) => {
                    let fw_cmd = ev.to_firmware_cmd();
                    if let Ok(mut st) = state.lock() {
                        let txt = format_status_text_6(&ev.st, &ev.dt).trim();
                        st.push_log(format!("模拟状态: {txt}"));
                        st.upsert_session(ev);
                    }
                    send_command_now(&state, &mut serial_port, &fw_cmd, false);
                }
                WorkerCmd::Ping => {
                    send_command_now(&state, &mut serial_port, &VfdCommand::Ping, true);
                }
                WorkerCmd::SendCmd(vfd_cmd) => {
                    // 同步本地预览状态
                    if let Ok(mut st) = state.lock() {
                        match &vfd_cmd {
                            VfdCommand::Brightness { val } => {
                                st.preview.brightness = (*val).clamp(1, 7);
                            }
                            VfdCommand::Power { val } => {
                                st.preview.power = *val != 0;
                            }
                            VfdCommand::Clear => {
                                st.local_override = None;
                                st.sessions.clear();
                            }
                            VfdCommand::Display {
                                text,
                                colons,
                                icons,
                                g6,
                                g6_mask,
                                led,
                                ttl,
                            } => {
                                if *ttl == 0 {
                                    st.local_override = None;
                                } else {
                                    st.local_override = Some(DisplayOverrideLocal {
                                        text: text.to_uppercase(),
                                        colons: *colons,
                                        icon_mask: if *icons <= 0xFF { *icons << 8 } else { *icons },
                                        g6_mode: *g6,
                                        g6_mask: *g6_mask,
                                        led_on: *led > 0,
                                        expires_at: Instant::now() + Duration::from_secs(*ttl as u64),
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                    send_command_now(&state, &mut serial_port, &vfd_cmd, false);
                }
                WorkerCmd::FetchV3Settings => {
                    let base = state
                        .lock()
                        .map(|s| s.config.device_http.clone())
                        .unwrap_or_default();
                    let url = format!("{}/get-setting", base.trim_end_matches('/'));
                    match ureq::get(&url).timeout(Duration::from_secs(2)).call() {
                        Ok(resp) => {
                            if let Ok(body) = resp.into_string() {
                                if let Ok(settings) = serde_json::from_str::<VfdSettings>(&body) {
                                    if let Ok(mut st) = state.lock() {
                                        st.v3_settings = settings;
                                        st.push_log("已从 VFD 拉取 V3 持久化配置");
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            if let Ok(mut st) = state.lock() {
                                st.push_log(format!("拉取 V3 配置失败: {e}"));
                            }
                        }
                    }
                }
                WorkerCmd::SaveV3Settings(settings) => {
                    let base = state
                        .lock()
                        .map(|s| s.config.device_http.clone())
                        .unwrap_or_default();
                    let url = format!("{}/save-setting", base.trim_end_matches('/'));
                    if let Ok(body) = serde_json::to_string(&settings) {
                        match ureq::post(&url)
                            .set("Content-Type", "application/json")
                            .timeout(Duration::from_secs(2))
                            .send_string(&body)
                        {
                            Ok(_) => {
                                if let Ok(mut st) = state.lock() {
                                    st.v3_settings = settings;
                                    st.push_log("已保存 V3 配置到 VFD LittleFS");
                                }
                            }
                            Err(e) => {
                                if let Ok(mut st) = state.lock() {
                                    st.last_error = Some(format!("保存 V3 配置失败: {e}"));
                                    st.push_log(format!("保存 V3 配置失败: {e}"));
                                }
                            }
                        }
                    }
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if let Ok(mut st) = state.lock() {
            st.prune_and_update_preview();
        }
    }
}

fn send_command_now(
    state: &Arc<Mutex<HubState>>,
    serial_port: &mut Option<Box<dyn SerialPort>>,
    cmd: &VfdCommand,
    expect_info: bool,
) {
    let Ok(payload_str) = serde_json::to_string(cmd) else {
        return;
    };
    let (mode, udp_addr, port_name) = match state.lock() {
        Ok(st) => (
            st.transport_mode,
            st.config.device_udp.clone(),
            st.config.serial_port.clone(),
        ),
        Err(_) => return,
    };

    let result = match mode {
        TransportMode::WifiUdp => send_via_udp(&udp_addr, payload_str.as_bytes(), expect_info),
        TransportMode::UsbSerial => {
            if serial_port.is_none() {
                match open_serial_no_reset(&port_name) {
                    Ok(p) => {
                        *serial_port = Some(p);
                        if let Ok(mut st) = state.lock() {
                            st.serial_open = true;
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            } else {
                Ok(())
            }
            .and_then(|_| {
                let p = serial_port.as_mut().unwrap();
                let res = send_via_serial(p, &payload_str, expect_info);
                if res.is_err() {
                    *serial_port = None;
                    if let Ok(mut st) = state.lock() {
                        st.serial_open = false;
                    }
                }
                res
            })
        }
    };

    if let Ok(mut st) = state.lock() {
        match result {
            Ok(Some(reply_json)) => {
                st.connected = true;
                st.last_error = None;
                if expect_info {
                    if let Ok(info) = serde_json::from_str::<DeviceInfo>(&reply_json) {
                        st.preview.brightness = info.brightness.clamp(1, 7);
                        st.preview.power = info.power;
                        st.push_log(format!(
                            "设备在线: {} · RSSI {} dBm · Heap {}B",
                            info.ip, info.rssi, info.heap
                        ));
                        st.device_info = Some(info);
                    }
                }
            }
            Ok(None) => {
                st.connected = true;
                st.last_error = None;
            }
            Err(err) => {
                st.connected = false;
                st.last_error = Some(err.clone());
                st.push_log(err);
            }
        }
    }
}
