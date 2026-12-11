use serde_json::Value;
use std::io::{self, IsTerminal, Read};
use std::net::UdpSocket;
use std::time::Duration;
use vfd_proto::{
    HarnessEvent, LinkConfig, VfdCommand, parse_antigravity_hook, parse_codex_hook, parse_dsh_hook,
};

struct CliArgs {
    source: String,
    event: Option<String>,
    state: Option<String>,
    detail: Option<String>,
    sid: Option<String>,
    text: Option<String>,
    ttl: Option<u32>,
    clear: bool,
    ping: bool,
    direct_only: bool,
    hook_mode: bool,
    device_addr: Option<String>,
    desktop_addr: Option<String>,
    extra_json_arg: Option<String>,
}

fn parse_args() -> CliArgs {
    let mut a = CliArgs {
        source: "agy".to_string(),
        event: None,
        state: None,
        detail: None,
        sid: None,
        text: None,
        ttl: None,
        clear: false,
        ping: false,
        direct_only: false,
        hook_mode: false,
        device_addr: None,
        desktop_addr: None,
        extra_json_arg: None,
    };

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--source" | "-s" => {
                if let Some(v) = it.next() {
                    a.source = v;
                }
            }
            "--event" | "-e" => a.event = it.next(),
            "--state" => a.state = it.next(),
            "--detail" | "--dt" => a.detail = it.next(),
            "--sid" => a.sid = it.next(),
            "--text" | "-t" => a.text = it.next(),
            "--ttl" => {
                if let Some(v) = it.next() {
                    a.ttl = v.parse().ok();
                }
            }
            "--device" => a.device_addr = it.next(),
            "--desktop" => a.desktop_addr = it.next(),
            "--clear" => a.clear = true,
            "--ping" => a.ping = true,
            "--direct" => a.direct_only = true,
            "--hook" => a.hook_mode = true,
            other => {
                // Codex `notify` 会把 JSON 作为最后一个位置参数传入
                if other.trim_start().starts_with('{') {
                    a.extra_json_arg = Some(other.to_string());
                }
            }
        }
    }
    a
}

fn send_to_desktop(addr: &str, payload: &[u8]) -> bool {
    let Ok(sock) = UdpSocket::bind("127.0.0.1:0") else {
        return false;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(20)));
    if sock.send_to(payload, addr).is_err() {
        return false;
    }
    let mut buf = [0u8; 32];
    match sock.recv(&mut buf) {
        Ok(n) if n >= 2 && &buf[..2] == b"OK" => true,
        _ => false,
    }
}

fn send_udp_fire(addr: &str, payload: &[u8]) -> bool {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return false;
    };
    sock.send_to(payload, addr).is_ok()
}

fn send_udp_request(addr: &str, payload: &[u8], timeout_ms: u64) -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = sock.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    sock.send_to(payload, addr).ok()?;
    let mut buf = [0u8; 1024];
    let n = sock.recv(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf[..n]).to_string())
}

fn dispatch_event(cfg: &LinkConfig, direct_only: bool, ev: &HarnessEvent) {
    if !direct_only {
        if let Ok(bytes) = serde_json::to_vec(ev) {
            if send_to_desktop(&cfg.desktop_udp, &bytes) {
                return;
            }
        }
    }
    // 降级直推模式同样遵守当前选中的 Harness 过滤配置
    if (cfg.direct_fallback || direct_only) && cfg.accepts_harness(&ev.src) {
        let cmd = ev.to_firmware_cmd();
        if let Ok(bytes) = serde_json::to_vec(&cmd) {
            let _ = send_udp_fire(&cfg.device_udp, &bytes);
        }
    }
}

fn read_stdin_if_piped() -> String {
    if io::stdin().is_terminal() {
        return String::new();
    }
    let mut s = String::new();
    let _ = io::stdin().read_to_string(&mut s);
    s
}

fn main() {
    let args = parse_args();
    let mut cfg = LinkConfig::load();
    if let Some(d) = args.device_addr {
        cfg.device_udp = d;
    }
    if let Some(d) = args.desktop_addr {
        cfg.desktop_udp = d;
    }

    // 1. 直接 Ping 硬件
    if args.ping {
        let cmd = VfdCommand::Ping;
        let payload = serde_json::to_vec(&cmd).unwrap();
        match send_udp_request(&cfg.device_udp, &payload, 500) {
            Some(reply) => println!("{reply}"),
            None => {
                eprintln!("No UDP reply from {}", cfg.device_udp);
                std::process::exit(1);
            }
        }
        return;
    }

    // 2. 清除显示
    if args.clear {
        let cmd = VfdCommand::Clear;
        let payload = serde_json::to_vec(&cmd).unwrap();
        let _ = send_udp_fire(&cfg.device_udp, &payload);
        if args.hook_mode {
            println!("{{}}");
        }
        return;
    }

    // 3. 手动直接推送 6 位文本
    if let Some(text) = args.text {
        let cmd = VfdCommand::Display {
            text,
            colons: 0,
            icons: 0x08,
            g6: 1,
            g6_mask: 0,
            led: 1,
            ttl: args.ttl.unwrap_or(10),
        };
        let payload = serde_json::to_vec(&cmd).unwrap();
        let _ = send_udp_fire(&cfg.device_udp, &payload);
        if args.hook_mode {
            println!("{{}}");
        }
        return;
    }

    // 4. 手动指定 state（测试或脚本直接调用）
    if let Some(state) = args.state {
        let src = match args.source.to_ascii_lowercase().as_str() {
            "agy" | "antigravity" => "AGY".to_string(),
            "cdx" | "codex" => "CDX".to_string(),
            "dsh" | "deepseek" => "DSH".to_string(),
            "cld" | "claude" => "CLD".to_string(),
            other => other.to_uppercase().chars().take(3).collect(),
        };
        let ev = HarnessEvent {
            src,
            sid: args.sid.unwrap_or_else(|| "manual".to_string()),
            st: state.to_uppercase(),
            dt: args.detail.unwrap_or_default().to_uppercase(),
            ttl: args.ttl.unwrap_or(0),
            tool_name: String::new(),
            workspace: String::new(),
            summary: "CLI trigger".to_string(),
        };
        dispatch_event(&cfg, args.direct_only, &ev);
        if args.hook_mode {
            println!("{{}}");
        }
        return;
    }

    // 5. Hook 模式：解析来自命令行参数（Codex notify）或 stdin 的 JSON
    let raw = args
        .extra_json_arg
        .unwrap_or_else(read_stdin_if_piped);
    let parsed: Value = serde_json::from_str(raw.trim()).unwrap_or_else(|_| Value::Object(Default::default()));

    let ev_opt = match args.source.to_ascii_lowercase().as_str() {
        "agy" | "antigravity" => parse_antigravity_hook(&parsed, args.event.as_deref()),
        "cdx" | "codex" => parse_codex_hook(&parsed, args.event.as_deref()),
        "dsh" | "deepseek" => parse_dsh_hook(&parsed, args.event.as_deref(), "DSH"),
        "cld" | "claude" => parse_dsh_hook(&parsed, args.event.as_deref(), "CLD"),
        other => {
            let tag: String = other.to_uppercase().chars().take(3).collect();
            parse_dsh_hook(&parsed, args.event.as_deref(), &tag)
        }
    };

    if let Some(mut ev) = ev_opt {
        if let Some(ttl) = args.ttl {
            ev.ttl = ttl;
        }
        dispatch_event(&cfg, args.direct_only, &ev);
    }

    // Hook 必须始终输出合法 JSON（空对象），零权限副作用
    println!("{{}}");
}
