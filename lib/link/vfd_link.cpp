#include <ArduinoJson.h>
#include <ESP8266WiFi.h>
#include <ESP8266mDNS.h>
#include <WiFiUdp.h>
#include <gui.h>
#include <rgb.h>
#include <store.h>
#include <vfd_link.h>
#include <web_server.h>

enum AgentStateCode : u8 {
    AGENT_NONE = 0,
    AGENT_START = 1,
    AGENT_THINK = 2,
    AGENT_TOOL = 3,
    AGENT_DONE = 4,
    AGENT_ERR = 5,
    AGENT_WAIT = 6,
};

struct DisplayOverride {
    bool active;
    char text[7];
    u8 colons;
    u32 icon_mask;
    u8 g6_mode;   // 0=off, 1=auto animate, 2=custom mask
    u8 g6_bits;
    int8_t led_mode;  // -1=unchanged, 0=off, 1=on, 2=blink
    u32 expire_ms;
};

struct AgentSlot {
    bool used;
    bool no_expire;
    char src[4];
    char sid[17];
    u8 state;
    char dt[3];
    u32 updated_ms;
    u32 expire_ms;
};

static VfdLinkCallbacks g_cb = {};
static WiFiUDP g_udp;
static bool g_net_started = false;
static bool g_mdns_started = false;

static DisplayOverride g_override = {};
static AgentSlot g_agents[VFD_LINK_MAX_AGENTS] = {};

static bool g_was_active = false;
static char g_last_text[7] = {0};
static u8 g_last_colons = 0xFF;
static u32 g_last_g6_ms = 0;
static u8 g_g6_frame = 0;
static u32 g_last_rotate_ms = 0;
static u8 g_rotate_idx = 0;
static u32 g_last_blink_ms = 0;
static bool g_blink_phase = false;
static u32 g_last_rec_blink_ms = 0;
static bool g_rec_blink_phase = true;

static char g_serial_buf[384];
static size_t g_serial_len = 0;

static const u32 G6_ANNO_FRAMES[9] = {
    ICON_G1_STYLE_4, ICON_G1_STYLE_5, ICON_G1_STYLE_6,
    ICON_G1_STYLE_1, ICON_G1_STYLE_2, ICON_G1_STYLE_3,
    ICON_G1_STYLE_7, ICON_G1_STYLE_8, ICON_G1_STYLE_9,
};

static inline bool is_expired(u32 now_ms, u32 expire_ms) {
    return (int32_t)(now_ms - expire_ms) >= 0;
}

static void copy_upper_pad(char* dst, size_t max_chars, const char* src, char pad) {
    size_t i = 0;
    if (src) {
        for (; i < max_chars && src[i] != '\0'; i++) {
            char c = src[i];
            if (c >= 'a' && c <= 'z') {
                c = c - 32;
            }
            dst[i] = c;
        }
    }
    for (; i < max_chars; i++) {
        dst[i] = pad;
    }
    dst[max_chars] = '\0';
}

static u8 parse_agent_state(const char* st) {
    if (!st) return AGENT_NONE;
    if (strcasecmp(st, "START") == 0) return AGENT_START;
    if (strcasecmp(st, "THINK") == 0 || strcasecmp(st, "RUN") == 0) return AGENT_THINK;
    if (strcasecmp(st, "TOOL") == 0) return AGENT_TOOL;
    if (strcasecmp(st, "DONE") == 0 || strcasecmp(st, "OK") == 0) return AGENT_DONE;
    if (strcasecmp(st, "ERR") == 0 || strcasecmp(st, "ERROR") == 0) return AGENT_ERR;
    if (strcasecmp(st, "WAIT") == 0 || strcasecmp(st, "ASK") == 0) return AGENT_WAIT;
    if (strcasecmp(st, "IDLE") == 0 || strcasecmp(st, "STOP") == 0) return AGENT_NONE;
    return AGENT_THINK;
}

static const char* agent_state_name(u8 st) {
    switch (st) {
        case AGENT_START: return "START";
        case AGENT_THINK: return "THINK";
        case AGENT_TOOL:  return "TOOL";
        case AGENT_DONE:  return "DONE";
        case AGENT_ERR:   return "ERR";
        case AGENT_WAIT:  return "WAIT";
        default:          return "IDLE";
    }
}

static u32 default_ttl_for_state(u8 st) {
    switch (st) {
        case AGENT_DONE:  return 5;   // 完成后保持 5 秒再自动恢复时钟
        default:          return 0;   // 进行中/思考/工具/等待/异常永不超时切回时钟
    }
}

static void set_status_led(int8_t led_mode) {
#ifdef BOARD_ESP07S_7DIG
    if (led_mode < 0) return;
    pinMode(RGB_LED_PIN, OUTPUT);
    if (led_mode == 0) {
        digitalWrite(RGB_LED_PIN, HIGH);  // active-LOW OFF
    } else if (led_mode == 1) {
        digitalWrite(RGB_LED_PIN, LOW);   // active-LOW ON
    } else {
        digitalWrite(RGB_LED_PIN, g_blink_phase ? LOW : HIGH);
    }
#else
    (void)led_mode;
#endif
}

static void upsert_agent(const char* src, const char* sid, u8 state, const char* dt, u32 ttl_sec) {
    char norm_src[4];
    copy_upper_pad(norm_src, 3, (src && src[0]) ? src : "AGY", ' ');

    char norm_sid[17];
    memset(norm_sid, 0, sizeof(norm_sid));
    if (sid && sid[0]) {
        strncpy(norm_sid, sid, 16);
    } else {
        strcpy(norm_sid, "default");
    }

    // 查找已有槽位
    int match = -1;
    int free_slot = -1;
    int oldest_slot = 0;
    u32 oldest_ms = 0xFFFFFFFF;
    u32 now = millis();

    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        if (g_agents[i].used) {
            if (strcmp(g_agents[i].src, norm_src) == 0 &&
                strcmp(g_agents[i].sid, norm_sid) == 0) {
                match = i;
                break;
            }
            if ((int32_t)(g_agents[i].updated_ms - oldest_ms) < 0 || oldest_ms == 0xFFFFFFFF) {
                oldest_ms = g_agents[i].updated_ms;
                oldest_slot = i;
            }
        } else if (free_slot < 0) {
            free_slot = i;
        }
    }

    if (state == AGENT_NONE) {
        if (match >= 0) {
            g_agents[match].used = false;
        }
        return;
    }

    int idx = (match >= 0) ? match : (free_slot >= 0 ? free_slot : oldest_slot);
    g_agents[idx].used = true;
    strcpy(g_agents[idx].src, norm_src);
    strcpy(g_agents[idx].sid, norm_sid);
    g_agents[idx].state = state;
    copy_upper_pad(g_agents[idx].dt, 2, (dt && dt[0]) ? dt : "", ' ');
    g_agents[idx].updated_ms = now;

    if (ttl_sec == 0) {
        ttl_sec = default_ttl_for_state(state);
    }
    if (ttl_sec == 0) {
        g_agents[idx].no_expire = true;
        g_agents[idx].expire_ms = 0;
    } else {
        if (ttl_sec > 3600) {
            ttl_sec = 3600;
        }
        g_agents[idx].no_expire = false;
        g_agents[idx].expire_ms = now + ttl_sec * 1000UL;
    }
}

static void build_info_json(String& out) {
    StaticJsonDocument<512> doc;
    doc["ok"] = true;
    doc["fw"] = VFD_LINK_FW_VERSION;
    doc["chipId"] = String(ESP.getChipId(), HEX);
    doc["ip"] = WiFi.isConnected() ? WiFi.localIP().toString() : "";
    doc["rssi"] = WiFi.isConnected() ? WiFi.RSSI() : 0;
    doc["brightness"] = g_cb.get_brightness ? g_cb.get_brightness() : 7;
    doc["power"] = g_cb.get_power ? (g_cb.get_power() ? true : false) : true;
    doc["page"] = g_cb.get_page ? g_cb.get_page() : 0;
    doc["override"] = g_override.active;
    doc["active"] = vfd_link_is_active();
    doc["text"] = g_last_text;
    doc["agents"] = vfd_link_active_agent_count();
    doc["heap"] = ESP.getFreeHeap();

    JsonArray arr = doc.createNestedArray("sessions");
    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        if (g_agents[i].used) {
            JsonObject o = arr.createNestedObject();
            o["src"] = g_agents[i].src;
            o["sid"] = g_agents[i].sid;
            o["st"] = agent_state_name(g_agents[i].state);
            o["dt"] = g_agents[i].dt;
        }
    }

    serializeJson(doc, out);
}

static bool handle_json_command(const char* payload, String& reply) {
    StaticJsonDocument<512> doc;
    DeserializationError err = deserializeJson(doc, payload);
    if (err) {
        reply = "{\"ok\":false,\"err\":\"bad_json\"}";
        return false;
    }

    const char* cmd = doc["cmd"] | "";

    if (strcmp(cmd, "ping") == 0 || strcmp(cmd, "info") == 0) {
        build_info_json(reply);
        return true;
    }

    if (strcmp(cmd, "clear") == 0) {
        vfd_link_clear_all();
        reply = "{\"ok\":true,\"cmd\":\"clear\"}";
        return true;
    }

    if (strcmp(cmd, "brightness") == 0) {
        u8 val = doc["val"] | 7;
        if (val < 1) val = 1;
        if (val > 7) val = 7;
        if (g_cb.set_brightness) {
            g_cb.set_brightness(val);
        }
        reply = "{\"ok\":true,\"cmd\":\"brightness\"}";
        return true;
    }

    if (strcmp(cmd, "power") == 0) {
        u8 val = doc["val"] | 1;
        if (g_cb.set_power) {
            g_cb.set_power(val ? 1 : 0);
        }
        reply = "{\"ok\":true,\"cmd\":\"power\"}";
        return true;
    }

    if (strcmp(cmd, "page") == 0) {
        u8 val = doc["val"] | 0;
        vfd_link_clear_all();
        if (g_cb.set_page) {
            g_cb.set_page(val);
        }
        reply = "{\"ok\":true,\"cmd\":\"page\"}";
        return true;
    }

    if (strcmp(cmd, "wifi") == 0) {
        const char* ssid = doc["ssid"] | "";
        const char* pwd = doc["pwd"] | "";
        if (ssid[0] == '\0') {
            reply = "{\"ok\":false,\"err\":\"empty_ssid\"}";
            return false;
        }
        web_connect_wifi(ssid, pwd);
        reply = "{\"ok\":true,\"cmd\":\"wifi\"}";
        return true;
    }

    if (strcmp(cmd, "display") == 0) {
        u32 ttl = doc["ttl"] | 15;
        if (ttl == 0) {
            g_override.active = false;
            reply = "{\"ok\":true,\"cmd\":\"display\",\"active\":false}";
            return true;
        }
        if (ttl > 300) ttl = 300;
        const char* txt = doc["text"] | "      ";
        copy_upper_pad(g_override.text, 6, txt, ' ');
        g_override.colons = doc["colons"] | 0;
        u32 raw_icons = doc["icons"] | 0;
        // 兼容直接传入低字节 (0x02/0x04/0x08/0x10) 或 24 位 ICON_* 宏
        if (raw_icons > 0 && raw_icons <= 0xFF) {
            g_override.icon_mask = (raw_icons << 8);
        } else {
            g_override.icon_mask = raw_icons;
        }
        g_override.g6_mode = doc["g6"] | 0;
        g_override.g6_bits = doc["g6Mask"] | 0;
        g_override.led_mode = doc["led"] | -1;
        g_override.expire_ms = millis() + ttl * 1000UL;
        g_override.active = true;
        vfd_gui_cancel_long_text();
        reply = "{\"ok\":true,\"cmd\":\"display\",\"active\":true}";
        return true;
    }

    if (strcmp(cmd, "agent") == 0) {
        const char* src = doc["src"] | "AGY";
        const char* sid = doc["sid"] | "default";
        const char* st_str = doc["st"] | "THINK";
        const char* dt = doc["dt"] | "";
        u32 ttl = doc["ttl"] | 0;
        u8 st = parse_agent_state(st_str);
        upsert_agent(src, sid, st, dt, ttl);
        if (st != AGENT_NONE) {
            vfd_gui_cancel_long_text();
        }
        reply = "{\"ok\":true,\"cmd\":\"agent\"}";
        return true;
    }

    reply = "{\"ok\":false,\"err\":\"unknown_cmd\"}";
    return false;
}

static void prune_expired(u32 now_ms) {
    if (g_override.active && is_expired(now_ms, g_override.expire_ms)) {
        g_override.active = false;
    }
    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        if (g_agents[i].used && !g_agents[i].no_expire &&
            is_expired(now_ms, g_agents[i].expire_ms)) {
            g_agents[i].used = false;
        }
    }
}

static void render_text_if_changed(const char* text6, u8 colons) {
    if (strncmp(g_last_text, text6, 6) != 0 || g_last_colons != colons) {
        strncpy(g_last_text, text6, 6);
        g_last_text[6] = '\0';
        g_last_colons = colons;
        vfd_gui_set_text(g_last_text);
        vfd_gui_set_maohao1((colons & 0x01) ? 1 : 0);
        vfd_gui_set_maohao2((colons & 0x02) ? 1 : 0);
    }
}

static void render_active_state(u32 now_ms) {
    if (now_ms - g_last_blink_ms >= 250) {
        g_last_blink_ms = now_ms;
        g_blink_phase = !g_blink_phase;
    }
    if (now_ms - g_last_rec_blink_ms >= 500) {
        g_last_rec_blink_ms = now_ms;
        g_rec_blink_phase = !g_rec_blink_phase;
    }
    if (now_ms - g_last_g6_ms >= 180) {
        g_last_g6_ms = now_ms;
        g_g6_frame = (g_g6_frame + 1) % 9;
    }

    // 1. 直接显示覆盖模式优先级最高
    if (g_override.active) {
        render_text_if_changed(g_override.text, g_override.colons);
        u32 icon = g_override.icon_mask;
        if (WiFi.isConnected()) {
            icon |= ICON_WIFI;
        }
        if (g_override.g6_mode == 1) {
            icon |= G6_ANNO_FRAMES[g_g6_frame];
        } else if (g_override.g6_mode == 2) {
            icon |= ((u32)g_override.g6_bits << 16);
        }
        vfd_gui_set_icon(icon, 0);
        set_status_led(g_override.led_mode);
        return;
    }

    // 2. 多 Harness 会话优先级挑选: WAIT > ERR > RUNNING(TOOL/THINK/START) > DONE
    int wait_idx = -1;
    int err_idx = -1;
    int done_idx = -1;
    int run_indices[VFD_LINK_MAX_AGENTS];
    int run_count = 0;

    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        if (!g_agents[i].used) continue;
        switch (g_agents[i].state) {
            case AGENT_WAIT:
                wait_idx = i;
                break;
            case AGENT_ERR:
                err_idx = i;
                break;
            case AGENT_TOOL:
            case AGENT_THINK:
            case AGENT_START:
                run_indices[run_count++] = i;
                break;
            case AGENT_DONE:
                done_idx = i;
                break;
            default:
                break;
        }
    }

    int chosen = -1;
    if (wait_idx >= 0) {
        chosen = wait_idx;
    } else if (err_idx >= 0) {
        chosen = err_idx;
    } else if (run_count > 0) {
        if (run_count > 1 && now_ms - g_last_rotate_ms >= 2200) {
            g_last_rotate_ms = now_ms;
            g_rotate_idx = (g_rotate_idx + 1) % run_count;
        } else if (g_rotate_idx >= run_count) {
            g_rotate_idx = 0;
        }
        chosen = run_indices[g_rotate_idx];
    } else if (done_idx >= 0) {
        chosen = done_idx;
    }

    if (chosen < 0) return;

    const AgentSlot& a = g_agents[chosen];
    char buf[7];
    memset(buf, ' ', 6);
    buf[6] = '\0';

    u32 icon = WiFi.isConnected() ? ICON_WIFI : 0;
    u8 colons = 0;
    int8_t led = 0;  // 运行 AI 任务期间板载 LED15 始终保持熄灭

    // 仅显示纯 6 位状态文案（不显示 Harness 名称），指示器使用 REC 间隔闪烁
    switch (a.state) {
        case AGENT_WAIT:
            memcpy(buf, "WAIT! ", 6);
            if (g_blink_phase) {
                icon |= ICON_REC | ICON_G1_ALL;
            }
            break;
        case AGENT_ERR:
            memcpy(buf, "ERROR!", 6);
            if (g_rec_blink_phase) {
                icon |= ICON_REC;
            }
            break;
        case AGENT_TOOL:
            if (strncmp(a.dt, "SH", 2) == 0) {
                memcpy(buf, "SHELL ", 6);
            } else if (strncmp(a.dt, "ED", 2) == 0) {
                memcpy(buf, "CODING", 6);
            } else if (strncmp(a.dt, "RD", 2) == 0) {
                memcpy(buf, "READ  ", 6);
            } else if (strncmp(a.dt, "WB", 2) == 0) {
                memcpy(buf, "BROWSE", 6);
            } else if (strncmp(a.dt, "AG", 2) == 0) {
                memcpy(buf, "AGENT ", 6);
            } else if (strncmp(a.dt, "BG", 2) == 0) {
                memcpy(buf, "BG RUN", 6);
            } else {
                memcpy(buf, "WORK  ", 6);
            }
            icon |= G6_ANNO_FRAMES[g_g6_frame];
            if (g_rec_blink_phase) {
                icon |= ICON_REC;
            }
            break;
        case AGENT_START:
            memcpy(buf, "START ", 6);
            icon |= G6_ANNO_FRAMES[g_g6_frame];
            if (g_rec_blink_phase) {
                icon |= ICON_REC;
            }
            break;
        case AGENT_DONE:
            memcpy(buf, "DONE! ", 6);
            break;
        case AGENT_THINK:
        default:
            if (strncmp(a.dt, "BG", 2) == 0) {
                memcpy(buf, "BG RUN", 6);
            } else {
                memcpy(buf, "THINK.", 6);
            }
            icon |= G6_ANNO_FRAMES[g_g6_frame];
            if (g_rec_blink_phase) {
                icon |= ICON_REC;
            }
            break;
    }

    // 如果有多个运行中会话，用第一个冒号常亮提示“并发中”
    if (run_count > 1 && (a.state == AGENT_TOOL || a.state == AGENT_THINK || a.state == AGENT_START)) {
        colons = 0x01;
    }

    render_text_if_changed(buf, colons);
    vfd_gui_set_icon(icon, 0);
    set_status_led(led);
}

static void poll_serial() {
    while (Serial.available() > 0) {
        char c = (char)Serial.read();
        if (c == '\r') continue;
        if (c == '\n') {
            if (g_serial_len > 0) {
                g_serial_buf[g_serial_len] = '\0';
                // 仅处理 JSON 行
                if (g_serial_buf[0] == '{') {
                    String reply;
                    handle_json_command(g_serial_buf, reply);
                    Serial.print("@VFD ");
                    Serial.println(reply);
                }
                g_serial_len = 0;
            }
        } else {
            if (g_serial_len < sizeof(g_serial_buf) - 1) {
                g_serial_buf[g_serial_len++] = c;
            } else {
                g_serial_len = 0;  // 溢出保护，丢弃异常长行
            }
        }
    }
}

static void poll_udp() {
    if (!g_net_started) return;
    int pkt_size = g_udp.parsePacket();
    if (pkt_size <= 0) return;

    char pkt[384];
    int len = g_udp.read(pkt, sizeof(pkt) - 1);
    if (len <= 0) return;
    pkt[len] = '\0';

    String reply;
    handle_json_command(pkt, reply);

    // 若调用方需要回包（如 ping/info），单播回发
    if (g_udp.remotePort() != 0) {
        g_udp.beginPacket(g_udp.remoteIP(), g_udp.remotePort());
        g_udp.write(reply.c_str(), reply.length());
        g_udp.endPacket();
    }
}

void vfd_link_init(const VfdLinkCallbacks* callbacks) {
    if (callbacks) {
        g_cb = *callbacks;
    }
    memset(&g_override, 0, sizeof(g_override));
    memset(g_agents, 0, sizeof(g_agents));
    g_serial_len = 0;
    g_was_active = false;
    g_last_text[0] = '\0';
    g_last_colons = 0xFF;
}

void vfd_link_start_net(void) {
    if (!WiFi.isConnected()) return;
    if (!g_net_started) {
        if (g_udp.begin(VFD_LINK_UDP_PORT)) {
            g_net_started = true;
            Serial.printf("VFD Link UDP listening on port %u\n", VFD_LINK_UDP_PORT);
        }
    }
    if (!g_mdns_started) {
        if (MDNS.begin("vfd-clock")) {
            MDNS.addService("vfd", "udp", VFD_LINK_UDP_PORT);
            MDNS.addService("http", "tcp", 80);
            g_mdns_started = true;
            Serial.println("mDNS responder started: vfd-clock.local");
        }
    }
}

void vfd_link_stop_net(void) {
    if (g_net_started) {
        g_udp.stop();
        g_net_started = false;
    }
    if (g_mdns_started) {
        MDNS.end();
        g_mdns_started = false;
    }
}

void vfd_link_register_http(ESP8266WebServer* server) {
    if (!server) return;
    server->on("/api/info", HTTP_GET, [server]() {
        String out;
        build_info_json(out);
        server->send(200, "application/json", out);
    });
    server->on("/api/cmd", HTTP_POST, [server]() {
        String body = server->arg("plain");
        String reply;
        bool ok = handle_json_command(body.c_str(), reply);
        server->send(ok ? 200 : 400, "application/json", reply);
    });
}

void vfd_link_clear_all(void) {
    g_override.active = false;
    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        g_agents[i].used = false;
    }
}

u8 vfd_link_active_agent_count(void) {
    u8 n = 0;
    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        if (g_agents[i].used) n++;
    }
    return n;
}

bool vfd_link_is_active(void) {
    if (g_override.active) return true;
    for (int i = 0; i < VFD_LINK_MAX_AGENTS; i++) {
        if (g_agents[i].used) return true;
    }
    return false;
}

void vfd_link_loop(void) {
    poll_serial();
    poll_udp();
    if (g_mdns_started) {
        MDNS.update();
    }

    u32 now = millis();
    prune_expired(now);

    bool active = vfd_link_is_active();
    if (active) {
        g_was_active = true;
        render_active_state(now);
    } else if (g_was_active) {
        g_was_active = false;
        g_last_text[0] = '\0';
        g_last_colons = 0xFF;
        if (!setting_obj.rgb_open) {
            set_status_led(0);
        }
        vfd_gui_clear();
        if (g_cb.on_resume_clock) {
            g_cb.on_resume_clock();
        }
    }
}
