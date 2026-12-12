#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

extern crate gpui_kit as gpui;

mod transport;
mod tray;
mod vfd_canvas;
mod vfd_font;

use crate::transport::{TransportMode, VfdHubHandle, WorkerCmd};
use crate::vfd_canvas::render_vfd_tube;
use gpui_kit::assets::Assets;
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IndexPath, Theme, ThemeMode, *};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Duration;
use vfd_proto::{HarnessEvent, LinkConfig, VfdCommand, format_status_text_6};

const HARNESS_OPTIONS: [(&str, &str); 5] = [
    ("AGY", "Antigravity"),
    ("CDX", "OpenAI Codex CLI"),
    ("DSH", "DeepSeek Harness (DSH)"),
    ("CLD", "Claude Code"),
    ("ALL", "全部 Harness（自动接收）"),
];

fn harness_index_for_code(code: &str) -> usize {
    HARNESS_OPTIONS
        .iter()
        .position(|(c, _)| c.eq_ignore_ascii_case(code))
        .unwrap_or(0)
}

fn harness_code_for_label(label: &str) -> &'static str {
    HARNESS_OPTIONS
        .iter()
        .find(|(_, l)| *l == label)
        .map(|(c, _)| *c)
        .unwrap_or("AGY")
}

struct VfdDesktopApp {
    hub: VfdHubHandle,
    ip_input: Entity<InputState>,
    serial_input: Entity<InputState>,
    direct_text_input: Entity<InputState>,
    long_text_input: Entity<InputState>,
    harness_select: Entity<SelectState<Vec<&'static str>>>,
    _subscriptions: Vec<Subscription>,
    _refresh_task: Task<()>,
}

impl VfdDesktopApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = VfdHubHandle::start();
        let cfg = hub
            .state
            .lock()
            .map(|s| s.config.clone())
            .unwrap_or_default();

        // 注册原生 Windows 系统托盘与关闭窗口拦截（支持后台运行）
        if let Ok(wh) = window.window_handle() {
            if let RawWindowHandle::Win32(handle) = wh.as_raw() {
                tray::init_tray(handle.hwnd.get(), hub.tx.clone());
            }
        }
        let state_for_close = hub.state.clone();
        window.on_window_should_close(cx, move |_, _| {
            let close_to_tray = state_for_close
                .lock()
                .map(|s| s.config.close_to_tray)
                .unwrap_or(true);
            if close_to_tray {
                tray::hide_main_window();
                false
            } else {
                tray::remove_tray();
                true
            }
        });

        let init_ip = cfg
            .device_udp
            .split(':')
            .next()
            .unwrap_or("192.168.6.173")
            .to_string();
        let init_serial = cfg.serial_port.clone();
        let init_harness_idx = harness_index_for_code(&cfg.selected_harness);

        let ip_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("192.168.6.173")
                .default_value(init_ip)
        });
        let serial_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("COM8")
                .default_value(init_serial)
        });
        let direct_text_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("6位ASCII文本，如 HELLO!")
                .default_value("HELLO!")
        });
        let long_text_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("V3 滚动长文字")
                .default_value("Hello VFD")
        });

        let labels: Vec<&'static str> = HARNESS_OPTIONS.iter().map(|(_, l)| *l).collect();
        let harness_select = cx.new(|cx| {
            SelectState::new(
                labels,
                Some(IndexPath::default().row(init_harness_idx)),
                window,
                cx,
            )
        });

        let sub_select = cx.subscribe_in(
            &harness_select,
            window,
            |this, _, ev: &SelectEvent<Vec<&'static str>>, _, cx| {
                if let SelectEvent::Confirm(Some(label)) = ev {
                    let code = harness_code_for_label(label);
                    this.hub
                        .send(WorkerCmd::SetSelectedHarness(code.to_string()));
                    cx.notify();
                }
            },
        );

        // 每 250ms 刷新一次 UI（同步虚拟 VFD 动画、实时时钟、状态列表）
        let _refresh_task = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let ok = this.update(cx, |_, cx| {
                cx.notify();
            });
            if ok.is_err() {
                break;
            }
        });

        Self {
            hub,
            ip_input,
            serial_input,
            direct_text_input,
            long_text_input,
            harness_select,
            _subscriptions: vec![sub_select],
            _refresh_task,
        }
    }

    fn current_harness_code(&self) -> String {
        let raw = self
            .hub
            .state
            .lock()
            .map(|s| s.config.selected_harness.clone())
            .unwrap_or_else(|_| "AGY".to_string());
        if raw.eq_ignore_ascii_case("ALL") {
            "AGY".to_string()
        } else {
            raw
        }
    }

    fn save_connection_config(&self, cx: &App) {
        let ip = self.ip_input.read(cx).value().trim().to_string();
        let port = self.serial_input.read(cx).value().trim().to_string();
        let mut cfg = self
            .hub
            .state
            .lock()
            .map(|s| s.config.clone())
            .unwrap_or_else(|_| LinkConfig::default());
        if !ip.is_empty() {
            cfg.device_udp = format!("{ip}:4210");
            cfg.device_http = format!("http://{ip}");
        }
        if !port.is_empty() {
            cfg.serial_port = port;
        }
        self.hub.send(WorkerCmd::UpdateConfig(cfg));
        self.hub.send(WorkerCmd::Ping);
    }

    fn push_direct_text(&self, cx: &App) {
        let text = self.direct_text_input.read(cx).value().to_string();
        self.hub.send(WorkerCmd::SendCmd(VfdCommand::Display {
            text,
            colons: 0,
            icons: 0x08,
            g6: 1,
            g6_mask: 0,
            led: 1,
            ttl: 20,
        }));
    }

    fn save_v3_settings(&self, cx: &App, anno_open: bool, rgb_open: bool) {
        let mut settings = self
            .hub
            .state
            .lock()
            .map(|s| s.v3_settings.clone())
            .unwrap_or_default();
        settings.anno_open = anno_open;
        settings.rgb_open = rgb_open;
        let lt = self.long_text_input.read(cx).value().trim().to_string();
        if !lt.is_empty() {
            settings.custom_long_text = lt;
        }
        self.hub.send(WorkerCmd::SaveV3Settings(settings));
    }

    fn simulate_status(&self, st: &str, dt: &str, ttl: u32, summary: &str) {
        let src = self.current_harness_code();
        self.hub.send(WorkerCmd::SimulateEvent(HarnessEvent {
            src,
            sid: "demo-session".into(),
            st: st.into(),
            dt: dt.into(),
            ttl,
            tool_name: String::new(),
            workspace: String::new(),
            summary: summary.into(),
        }));
    }
}

fn card_box() -> Div {
    div()
        .rounded(px(12.0))
        .border_1()
        .border_color(rgb(0x232a32))
        .bg(rgb(0x13181e))
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
}

fn section_title(title: &'static str) -> impl IntoElement {
    div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0xd8e2ec))
        .child(title)
}

fn state_badge_color(st: &str) -> Hsla {
    match st {
        "WAIT" => hsla(38.0 / 360.0, 0.95, 0.54, 1.0),
        "ERR" => hsla(4.0 / 360.0, 0.85, 0.56, 1.0),
        "DONE" => hsla(142.0 / 360.0, 0.72, 0.48, 1.0),
        _ => hsla(176.0 / 360.0, 0.85, 0.50, 1.0),
    }
}

impl Render for VfdDesktopApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = {
            let st = self.hub.state.lock().unwrap();
            (
                st.preview.clone(),
                st.connected,
                st.transport_mode,
                st.hub_listening,
                st.device_info.clone(),
                st.v3_settings.clone(),
                st.available_ports.clone(),
                st.sessions.values().cloned().collect::<Vec<_>>(),
                st.logs.iter().cloned().collect::<Vec<_>>(),
                st.last_error.clone(),
                st.config.desktop_udp.clone(),
                st.config.close_to_tray,
            )
        };

        let (
            preview,
            connected,
            transport_mode,
            hub_listening,
            device_info,
            v3_settings,
            available_ports,
            mut sessions,
            logs,
            last_error,
            desktop_udp,
            close_to_tray,
        ) = snapshot;

        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let now = std::time::Instant::now();

        let status_text = if let Some(info) = &device_info {
            if connected {
                format!(
                    "在线 · {} · RSSI {} dBm · FW {}",
                    if info.ip.is_empty() { "USB" } else { &info.ip },
                    info.rssi,
                    info.fw
                )
            } else {
                "离线（点击 Ping 重连）".to_string()
            }
        } else if connected {
            "已连接".to_string()
        } else {
            "未连接".to_string()
        };

        let mut brightness_row = div().flex().flex_row().gap(px(6.0)).items_center();
        for lv in 1u8..=7u8 {
            let active = preview.brightness.clamp(1, 7) == lv;
            let mut btn = Button::new(("br", lv as usize))
                .small()
                .label(format!("{lv}"))
                .on_click(cx.listener(move |this, _, _, _| {
                    this.hub
                        .send(WorkerCmd::SendCmd(VfdCommand::Brightness { val: lv }));
                }));
            if active {
                btn = btn.primary();
            }
            brightness_row = brightness_row.child(btn);
        }

        let mut sessions_col = div().flex().flex_col().gap(px(8.0));
        if sessions.is_empty() {
            sessions_col = sessions_col.child(
                div()
                    .rounded(px(8.0))
                    .bg(rgb(0x0d1217))
                    .p(px(12.0))
                    .text_xs()
                    .text_color(rgb(0x7c8b99))
                    .child("当前空闲，VFD 正常显示时钟。屏幕仅显示工作状态（如 THINK. / CODING / SHELL / WAIT! / DONE!），不显示 Harness 名称。"),
            );
        } else {
            for s in &sessions {
                let ttl_label = match s.expires_at {
                    Some(exp) => format!("{}s 后回时钟", exp.saturating_duration_since(now).as_secs()),
                    None => "进行中".to_string(),
                };
                let st_color = state_badge_color(&s.event.st);
                let vfd_label = format_status_text_6(&s.event.st, &s.event.dt)
                    .trim()
                    .to_string();
                let detail_line = if !s.event.tool_name.is_empty() {
                    format!("{} · {}", s.event.tool_name, s.event.summary)
                } else {
                    s.event.summary.clone()
                };
                sessions_col = sessions_col.child(
                    div()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(rgb(0x232c36))
                        .bg(rgb(0x0e1319))
                        .px(px(10.0))
                        .py(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(1.5))
                                                .rounded(px(4.0))
                                                .bg(st_color)
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(0x041014))
                                                .child(vfd_label),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0xc6d3df))
                                                .child(if s.event.workspace.is_empty() {
                                                    detail_line
                                                } else {
                                                    format!("[{}] {}", s.event.workspace, detail_line)
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x6e7f90))
                                        .child(ttl_label),
                                ),
                        ),
                );
            }
        }

        let mut logs_col = div().flex().flex_col().gap(px(3.0));
        for line in logs.iter().rev().take(8) {
            logs_col = logs_col.child(
                div()
                    .text_xs()
                    .text_color(rgb(0x7c8b99))
                    .child(line.clone()),
            );
        }

        let ports_hint = if available_ports.is_empty() {
            "可用串口: 无".to_string()
        } else {
            format!("检测到串口: {}", available_ports.join(", "))
        };

        div()
            .size_full()
            .bg(rgb(0x0b0f14))
            .text_color(rgb(0xe6edf3))
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            // 1. 顶部标题与连接/后台控制栏
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(hsla(172.0 / 360.0, 0.90, 0.62, 1.0))
                                    .child("VFD Studio · 7-BT-317NK"),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(if connected {
                                        hsla(152.0 / 360.0, 0.55, 0.22, 1.0)
                                    } else {
                                        hsla(0.0, 0.45, 0.24, 1.0)
                                    })
                                    .text_xs()
                                    .text_color(rgb(0xe6edf3))
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child({
                                let mut b = Button::new("mode-wifi")
                                    .small()
                                    .label("Wi-Fi UDP")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.hub
                                            .send(WorkerCmd::SetTransport(TransportMode::WifiUdp));
                                        this.hub.send(WorkerCmd::Ping);
                                    }));
                                if transport_mode == TransportMode::WifiUdp {
                                    b = b.primary();
                                }
                                b
                            })
                            .child({
                                let mut b = Button::new("mode-usb")
                                    .small()
                                    .label("USB 串口")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.hub.send(WorkerCmd::SetTransport(
                                            TransportMode::UsbSerial,
                                        ));
                                        this.hub.send(WorkerCmd::Ping);
                                    }));
                                if transport_mode == TransportMode::UsbSerial {
                                    b = b.primary();
                                }
                                b
                            })
                            .child(
                                Button::new("btn-ping")
                                    .small()
                                    .label("Ping")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.hub.send(WorkerCmd::Ping);
                                    })),
                            )
                            .child(
                                Button::new("btn-clear")
                                    .small()
                                    .label("恢复时钟")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.hub.send(WorkerCmd::SendCmd(VfdCommand::Clear));
                                    })),
                            )
                            .child(
                                Button::new("btn-tray")
                                    .small()
                                    .label("后台托盘")
                                    .on_click(|_, _, _| {
                                        tray::hide_main_window();
                                    }),
                            ),
                    ),
            )
            // 2. 1:1 虚拟荧光管实时预览屏
            .child(render_vfd_tube(&preview))
            // 3. 错误提示条（如有）
            .when_some(last_error, |el, err| {
                el.child(
                    div()
                        .rounded(px(8.0))
                        .bg(hsla(4.0 / 360.0, 0.55, 0.20, 1.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_xs()
                        .text_color(rgb(0xffcdc8))
                        .child(format!("通信提示: {err}")),
                )
            })
            // 4. 下方双栏主工作区
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .gap(px(14.0))
                    // 左栏：硬件控制 & V3 配置
                    .child(
                        div()
                            .w(px(470.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            // 连接与后台设置卡
                            .child(
                                card_box()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(section_title("设备连接（Wi-Fi / USB）"))
                                            .child(
                                                Switch::new("sw-close-tray")
                                                    .checked(close_to_tray)
                                                    .label("关闭时后台托盘")
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, _| {
                                                            this.hub.send(
                                                                WorkerCmd::SetCloseToTray(*checked),
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap(px(8.0))
                                            .items_center()
                                            .child(div().w(px(170.0)).child(Input::new(&self.ip_input)))
                                            .child(div().w(px(95.0)).child(Input::new(&self.serial_input)))
                                            .child(
                                                Button::new("save-conn")
                                                    .small()
                                                    .primary()
                                                    .label("保存测试")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.save_connection_config(cx);
                                                    })),
                                            )
                                            .child(
                                                Button::new("refresh-ports")
                                                    .small()
                                                    .label("扫串口")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.hub.send(WorkerCmd::RefreshPorts);
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x7c8b99))
                                            .child(ports_hint),
                                    ),
                            )
                            // 即时硬件控制卡
                            .child(
                                card_box()
                                    .child(section_title("实时硬件控制"))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x9fb0c0))
                                                    .child("亮度 (1~7 感知均匀)"),
                                            )
                                            .child(brightness_row),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                Switch::new("sw-power")
                                                    .checked(preview.power)
                                                    .label("屏幕电源")
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, _| {
                                                            this.hub.send(WorkerCmd::SendCmd(
                                                                VfdCommand::Power {
                                                                    val: if *checked { 1 } else { 0 },
                                                                },
                                                            ));
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("pg-0")
                                                    .small()
                                                    .label("时钟页")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.hub.send(WorkerCmd::SendCmd(
                                                            VfdCommand::Page { val: 0 },
                                                        ));
                                                    })),
                                            )
                                            .child(
                                                Button::new("pg-1")
                                                    .small()
                                                    .label("滚动文字")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.hub.send(WorkerCmd::SendCmd(
                                                            VfdCommand::Page { val: 1 },
                                                        ));
                                                    })),
                                            )
                                            .child(
                                                Button::new("pg-2")
                                                    .small()
                                                    .label("显示 IP")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.hub.send(WorkerCmd::SendCmd(
                                                            VfdCommand::Page { val: 2 },
                                                        ));
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap(px(8.0))
                                            .items_center()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(Input::new(&self.direct_text_input)),
                                            )
                                            .child(
                                                Button::new("send-text")
                                                    .small()
                                                    .primary()
                                                    .label("推送 6 位文本")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.push_direct_text(cx);
                                                    })),
                                            ),
                                    ),
                            )
                            // V3 固件配置同步卡
                            .child(
                                card_box()
                                    .child(section_title("V3 固件持久化配置 (LittleFS)"))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(16.0))
                                            .child(
                                                Switch::new("sw-anno")
                                                    .checked(v3_settings.anno_open)
                                                    .label("左侧 G6 动画")
                                                    .on_click(cx.listener(
                                                        move |this, checked: &bool, _, cx| {
                                                            this.save_v3_settings(
                                                                cx,
                                                                *checked,
                                                                v3_settings.rgb_open,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Switch::new("sw-led")
                                                    .checked(v3_settings.rgb_open)
                                                    .label("板载 LED15")
                                                    .on_click(cx.listener(
                                                        move |this, checked: &bool, _, cx| {
                                                            this.save_v3_settings(
                                                                cx,
                                                                v3_settings.anno_open,
                                                                *checked,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap(px(8.0))
                                            .items_center()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(Input::new(&self.long_text_input)),
                                            )
                                            .child(
                                                Button::new("btn-save-v3")
                                                    .small()
                                                    .label("写入固件")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.save_v3_settings(
                                                            cx,
                                                            v3_settings.anno_open,
                                                            v3_settings.rgb_open,
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("btn-load-v3")
                                                    .small()
                                                    .label("读取")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.hub.send(WorkerCmd::FetchV3Settings);
                                                    })),
                                            ),
                                    ),
                            ),
                    )
                    // 右栏：Harness 下拉选择连接 + 纯状态展示 + 日志
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                card_box()
                                    .flex_1()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(section_title("Harness 连接与实时状态"))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if hub_listening {
                                                        hsla(152.0 / 360.0, 0.72, 0.55, 1.0)
                                                    } else {
                                                        hsla(4.0 / 360.0, 0.80, 0.60, 1.0)
                                                    })
                                                    .child(if hub_listening {
                                                        format!("● 后台监听 udp://{desktop_udp}")
                                                    } else {
                                                        "● Hub 未启动".to_string()
                                                    }),
                                            ),
                                    )
                                    // 下拉菜单选择要连接的 Harness
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x9fb0c0))
                                                    .child("连接目标"),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(
                                                        Select::new(&self.harness_select)
                                                            .placeholder("选择要连接的 Harness"),
                                                    ),
                                            ),
                                    )
                                    // 纯状态快捷测试按钮
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .gap(px(6.0))
                                            .child(
                                                Button::new("sim-think")
                                                    .small()
                                                    .label("思考 THINK.")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.simulate_status(
                                                            "THINK",
                                                            "RN",
                                                            0,
                                                            "模型思考中...",
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("sim-code")
                                                    .small()
                                                    .label("改码 CODING")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.simulate_status(
                                                            "TOOL",
                                                            "ED",
                                                            0,
                                                            "正在编辑代码",
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("sim-shell")
                                                    .small()
                                                    .label("命令 SHELL")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.simulate_status(
                                                            "TOOL",
                                                            "SH",
                                                            0,
                                                            "正在执行终端命令",
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("sim-wait")
                                                    .small()
                                                    .label("等审批 WAIT!")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.simulate_status(
                                                            "WAIT",
                                                            "WT",
                                                            0,
                                                            "等待人工确认/审批",
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("sim-err")
                                                    .small()
                                                    .label("报错 ERROR!")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.simulate_status(
                                                            "ERR",
                                                            "ER",
                                                            0,
                                                            "工具执行异常",
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("sim-done")
                                                    .small()
                                                    .label("完成 DONE!")
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.hub
                                                            .send(WorkerCmd::SendCmd(VfdCommand::Clear));
                                                        this.simulate_status(
                                                            "DONE",
                                                            "OK",
                                                            5,
                                                            "任务已完成",
                                                        );
                                                    })),
                                            ),
                                    )
                                    .child(sessions_col),
                            )
                            // 通信活动日志
                            .child(
                                card_box()
                                    .child(section_title("状态活动日志"))
                                    .child(logs_col),
                            ),
                    ),
            )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);

            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1100.0), px(740.0)),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("VFD Studio · CCY-VFD-7BT317NK 上位机".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };

            gpui_kit::open_window(window_options, cx, |window, cx| {
                cx.new(|cx| VfdDesktopApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
