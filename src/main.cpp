/***********************************************************************************************
 * 版权声明：
 * 本源代码的版权归 [saisaiwa] 所有。
 *
 * 未经版权所有者明确授权，不得将本代码的任何部分用于商业用途，包括但不限于出售、出租、许可或发布。
 * 仅限个人学习、研究、非盈利性用途下使用。如果您有其他用途的需求，请联系
 *[yustart@foxmail.com] 进行授权。
 *
 * 在遵循以下条件的情况下，您可以自由修改、使用和分发本代码：
 * - 您必须保留此版权声明的所有内容。
 * - 您不得用于任何违法、滥用、恶意的活动。
 * - 您的使用不应损害任何个人、组织或作者的声誉。
 *
 * 作者不承担因使用本代码而产生的任何担保责任。作者对因使用本代码所导致的任何直接或间接损失不承担责任。
 * Github: https://github.com/ccy-studio/CCY-VFD-7BT317NK
 ***********************************************************************************************/

/*
 * @Description:
 * @Author: chenzedeng
 * @Date: 2023-07-28 21:57:30
 * @LastEditTime: 2023-08-22 16:28:54
 */

#include <Arduino.h>
#include <NTPClient.h>
#include <Ticker.h>
#include <WiFiUdp.h>
#include <buzzer.h>
#include <coredecls.h>
#include <gui.h>
#include <rgb.h>
#include <service.h>
#include <vfd_link.h>
#include <web_server.h>

void set_key_listener();
IRAM_ATTR void handle_key_interrupt();
#ifdef BOARD_ESP07S_7DIG
void process_keys();
#endif
void getTimeInfo();
void configModeCallback(WiFiManager* myWiFiManager);
void configModeTimeoutError();
void set_tick();
void task_anno_fun();
void task_led_fun();
void task_time_refresh_fun();
void vfd_synchronous();
void power_handle(u8 state);
void alarm_handle(u8 state);
void countdown_handle(u8 state, u8 hour, u8 min, u8 sec);

u8 power = 1;       // 电源
u8 countdounw = 0;  // 是否开启计数器模式
u8 ota_runn = 0;    // OTA升级是否进行？

u32 key_filter_sec = 0;  // 按键防抖
u32 k1_last_time = 0;    // 按键1的上一次按下触发时间记录
u8 key_last_pin = 0;     // 记录上一次按下的按键PIN

tm timeinfo;  // 时间对象
time_t now;
WiFiUDP ntpUDP;
NTPClient timeClient(ntpUDP, NTP3, 8 * 3600, 21600000);  // 6小时更新一次
String time_str = String();
u8 mh_state = 0;     // 冒号显示状态
u8 light_level = 7;  // 亮度等级

const u8 style_max = 3;         // 页面展示样式支持总数
u8 style_page = STYLE_DEFAULT;  // 页面显示样式

// 定时器初始化
Ticker task_anno;          // 动画执行器
Ticker task_led;           // LED执行器
Ticker task_time_refresh;  // 时间刷新

void setup() {
    Serial.begin(115200);

#ifdef BOARD_ESP07S_7DIG
    // 优先初始化交流灯丝 PWM(GPIO2) 与单色 LED(GPIO15 熄灭)
    rgb_clear();
    vfd_gui_init();
    set_key_listener();
#else
    set_key_listener();

    // 蜂鸣器初始化
    buzzer_setup(handle_key_interrupt);

    // 初始化VFD
    delay(500);
    vfd_gui_init();
#endif
    vfd_gui_set_blk_level(light_level);
    vfd_gui_set_text("vfd-03");
    delay(500);
    vfd_gui_set_text("start.");

    // 初始化StoreFS
    store_init();
    // 读数据
    store_get_setting(&setting_obj);

    // 注册上位机 / Harness 通信回调
    VfdLinkCallbacks link_cb = {
        [](u8 level) {
            light_level = level & 0x07;
            vfd_gui_set_blk_level(light_level);
        },
        []() -> u8 { return light_level; },
        [](u8 on) { power_handle(on ? 1 : 0); },
        []() -> u8 { return power; },
        [](u8 page) {
            style_page = page % style_max;
            vfd_gui_cancel_long_text();
        },
        []() -> u8 { return style_page; },
        []() { task_time_refresh_fun(); },
    };
    vfd_link_init(&link_cb);

    web_setup(configModeCallback, configModeTimeoutError);

    Serial.printf("Keys init: KEY1(IO%d)=%d KEY2(IO%d)=%d\n",
                  KEY1, digitalRead(KEY1), KEY2, digitalRead(KEY2));

    if (WiFi.isConnected()) {
        vfd_gui_set_long_text("wifi connected", 210, 1);
        vfd_gui_set_long_text(WiFi.localIP().toString().c_str(), 210, 1);
        vfd_gui_set_text("load.");
        timeClient.begin();
        getTimeInfo();
    } else {
        vfd_gui_set_text("ap-run");
    }

    buzzer_play_di();
}

void loop() {
    if (ota_runn) {
        return;
    }
#ifdef BOARD_ESP07S_7DIG
    process_keys();
#endif
    vfd_link_loop();
    getTimeInfo();
    if (power) {
        // 如果正在计时这个方法不能执行否则阻塞会导致计时不准
        if (!countdounw) {
            web_loop();
            vfd_synchronous();
            set_tick();
        }
        logic_handler_countdown(&timeinfo, countdown_handle);
    }
    // 开关机处理
    logic_handler_auto_power(&timeinfo, power_handle);
    logic_handler_alarm_clock(&timeinfo, alarm_handle);
}

void set_key_listener() {
#ifdef BOARD_ESP07S_7DIG
    pinMode(KEY1, INPUT_PULLUP);
    pinMode(KEY2, INPUT_PULLUP);
    // 中断仅用于打断阻塞滚动文字，实际按键逻辑在 loop 中安全防抖处理
    attachInterrupt(digitalPinToInterrupt(KEY1), handle_key_interrupt, FALLING);
    attachInterrupt(digitalPinToInterrupt(KEY2), handle_key_interrupt, FALLING);
#else
    pinMode(KEY1, INPUT);
    pinMode(KEY2, INPUT);
    pinMode(KEY3, INPUT);
    // 注册按键中断函数
    attachInterrupt(digitalPinToInterrupt(KEY1), handle_key_interrupt, CHANGE);
    attachInterrupt(digitalPinToInterrupt(KEY2), handle_key_interrupt, CHANGE);
    attachInterrupt(digitalPinToInterrupt(KEY3), handle_key_interrupt, CHANGE);
#endif
}

void configModeTimeoutError() {
    delay(500);
    vfd_gui_set_long_text("connect timeout Please power up again!", 200, 1);
}

void configModeCallback(WiFiManager* myWiFiManager) {
    Serial.println("Entered config mode");
    Serial.println(WiFi.softAPIP());
    Serial.println(myWiFiManager->getConfigPortalSSID());
    vfd_gui_clear();
    vfd_gui_set_text("ap-run");
}

void getTimeInfo() {
    static bool ntp_started = false;
    if (!WiFi.isConnected()) {
        return;
    }
    if (!ntp_started) {
        timeClient.begin();
        ntp_started = true;
    }
    timeClient.update();
    now = timeClient.getEpochTime();
    localtime_r(&now, &timeinfo);
}

//////////////////////////////////////////////////////////////////////////////////
//// 外部按键中断处理
//////////////////////////////////////////////////////////////////////////////////

#ifdef BOARD_ESP07S_7DIG
IRAM_ATTR void handle_key_interrupt() {
    vfd_gui_cancel_long_text();
}

void process_keys() {
    static bool key1_pressed = false;
    static u32 key1_press_ms = 0;
    static bool key1_long_handled = false;
    static u32 last_key2_ms = 0;
    static bool combo_handled = false;

    bool k1 = (digitalRead(KEY1) == LOW);
    bool k2 = (digitalRead(KEY2) == LOW);
    u32 now_ms = millis();

    // 任意按键在关机态唤醒，或在倒计时态取消计时
    if (k1 || k2) {
        if (!power) {
            power_handle(1);
            delay(250);
            return;
        }
        if (countdounw) {
            countdounw = 0;
            logic_handler_countdown_stop();
            delay(250);
            return;
        }
    }

    // 双键同时按下：开关 Wi-Fi
    if (k1 && k2) {
        if (!combo_handled) {
            combo_handled = true;
            key1_pressed = false;
            if (WiFi.isConnected()) {
                web_stop();
            } else {
                ESP.restart();
            }
        }
        return;
    } else if (!k1 && !k2) {
        combo_handled = false;
    }

    // KEY1 (GPIO5): 短按切页，长按 >= 5 秒重置 Wi-Fi（防误触）
    if (k1 && !combo_handled) {
        if (!key1_pressed) {
            key1_pressed = true;
            key1_press_ms = now_ms;
            key1_long_handled = false;
        } else if (!key1_long_handled && (now_ms - key1_press_ms >= 5000)) {
            key1_long_handled = true;
            Serial.println("长按 KEY1 (5s) 触发重置 WiFi");
            wifi_erase();
            ESP.restart();
        }
    } else if (key1_pressed) {
        u32 held_ms = now_ms - key1_press_ms;
        key1_pressed = false;
        if (!key1_long_handled && held_ms >= 50) {
            Serial.println("KEY1 FN");
            if (vfd_link_is_active()) {
                vfd_link_clear_all();
            } else {
                style_page = (style_page + 1) % style_max;
            }
            vfd_gui_cancel_long_text();
        }
    }

    // KEY2 (GPIO4): 短按循环切换亮度 0~7
    if (k2 && !combo_handled && (now_ms - last_key2_ms >= 250)) {
        last_key2_ms = now_ms;
        light_level = (light_level + 1) % 8;
        Serial.printf("KEY2 Light: %u\n", light_level);
        vfd_gui_set_blk_level(light_level);
    }
}
#else
IRAM_ATTR void handle_key_interrupt() {
    u32 filter_sec = (micros() - key_filter_sec) / 1000;
    if (filter_sec < 500) {
        return;
    }
    if (!power) {
        // 如果是休眠关机下，触发按键直接开机
        power_handle(1);
        key_filter_sec = micros();
        return;
    }
    if (countdounw) {
        // 如果是计时器模式，点击按键则取消计时
        countdounw = 0;
        logic_handler_countdown_stop();
        key_filter_sec = micros();
        return;
    }
    if (digitalRead(KEY3) && !digitalRead(KEY1) && !digitalRead(KEY2)) {
        // WIFI设置打开或者关闭
        if (WiFi.isConnected()) {
            // 如打开就关闭
            web_stop();
        } else {
            // 如果关闭就打开
            // 打开比较耗时且还要检测是否配网，一套流程下来其实就是setup内初始化了.倒不如重启ESP
            ESP.restart();
        }
    } else if (!digitalRead(KEY1)) {
        key_last_pin = KEY1;
        k1_last_time = 0;
        Serial.println("Light-");
        if (light_level == 2) {
            light_level = 1;
        } else if (light_level == 7) {
            light_level = 2;
        }
        vfd_gui_set_blk_level(light_level);
    } else if (!digitalRead(KEY2)) {
        key_last_pin = KEY2;
        k1_last_time = 0;
        Serial.println("Light+");
        if (light_level == 2) {
            light_level = 7;
        } else if (light_level == 1) {
            light_level = 2;
        }
        vfd_gui_set_blk_level(light_level);
    } else if (!digitalRead(KEY3)) {
        key_last_pin = KEY3;
        Serial.println("FN");
        style_page = (style_page + 1) % style_max;
        k1_last_time = micros();
        vfd_gui_cancel_long_text();
    } else if (digitalRead(KEY3)) {
        // 高
        if (digitalRead(KEY1) && digitalRead(KEY2) && key_last_pin == KEY3) {
            u32 sec = (micros() - k1_last_time) / 1000;
            if (k1_last_time != 0 && sec > 2000) {
                Serial.println("长按操作触发");
                // 如果长按到松下有2秒,执行重置WIFI的操作
                wifi_erase();
                ESP.restart();
            } else {
                k1_last_time = 0;
            }
        }
    }
    key_filter_sec = micros();
}
#endif

//////////////////////////////////////////////////////////////////////////////////
//// Task 异步任务
//////////////////////////////////////////////////////////////////////////////////

/**
 * 执行器-> G1动画执行器
 */
void task_anno_fun() {
    if (vfd_link_is_active()) {
        return;
    }
    vfd_gui_anno_for_g1(0);
}

void task_led_fun() {
    if (vfd_link_is_active()) {
        return;
    }
    rgb_set_style(setting_obj.rgb_style);
    rgb_set_brightness(setting_obj.rgb_brightness);
    rbg_frame_update();
}

void task_time_refresh_fun() {
    if (vfd_link_is_active()) {
        return;
    }
    if (web_is_portal_active()) {
        vfd_gui_set_text("ap-run");
        vfd_gui_set_icon(mh_state ? ICON_WIFI : ICON_NONE, 0);
        mh_state = !mh_state;
        return;
    }
    if (style_page == STYLE_DEFAULT) {
        String timeStr = timeClient.getFormattedTime();
        timeStr.replace(":", "");
        vfd_gui_set_text(timeStr.c_str());
        vfd_gui_set_maohao1(mh_state);
        vfd_gui_set_maohao2(mh_state);
        mh_state = !mh_state;
    }
    vfd_gui_set_icon(ICON_CLOCK, 1);
    if (WiFi.isConnected()) {
        vfd_gui_set_icon(ICON_WIFI | vfd_gui_get_save_icon(), 0);
    }
}

void set_tick() {
    if (!task_time_refresh.active()) {
        task_time_refresh.attach_ms(VFD_TIME_FRAME, task_time_refresh_fun);
    }

    // G1动画设置
    if (setting_obj.anno_open) {
        if (!task_anno.active()) {
            task_anno.attach_ms(G1_ANNO_FRAME, task_anno_fun);
        }
    } else {
        if (task_anno.active()) {
            task_anno.detach();
        }
    }

    // rgb设置
    if (setting_obj.rgb_open) {
        if (!task_led.active()) {
            rgb_setup();
            task_led.attach_ms(RGB_ANNO_FRAME, task_led_fun);
        }
    } else {
        if (task_led.active()) {
            task_led.detach();
            rgb_clear();
        }
    }
}

//////////////////////////////////////////////////////////////////////////////////
//// 同步阻塞任务
//////////////////////////////////////////////////////////////////////////////////

void vfd_synchronous() {
    if (vfd_link_is_active()) {
        return;
    }
    if (style_page == STYLE_CUSTOM_1) {
        static char long_text[50];
        if (strlen(setting_obj.custom_long_text) != 0 &&
            strcmp(long_text, setting_obj.custom_long_text)) {
            delay(50);
            memset(long_text, 0, sizeof(long_text));
            memcpy(long_text, setting_obj.custom_long_text,
                   sizeof(setting_obj.custom_long_text));
        }
        vfd_gui_set_long_text(long_text, setting_obj.custom_long_text_frame, 2);
    } else if (style_page == STYLE_CUSTOM_2) {
        if (WiFi.isConnected()) {
            vfd_gui_set_long_text(WiFi.localIP().toString().c_str(), 210, 1);
        } else {
            vfd_gui_set_long_text("WiFi not connected", 210, 1);
        }
    }
}

/**
 * 处理开关机
 */
void power_handle(u8 state) {
    if (power == state) {
        return;
    }
    if (!state) {
        countdounw = 0;
        logic_handler_countdown_stop();
        web_stop();
        task_time_refresh.detach();
        task_anno.detach();
        task_led.detach();
        rgb_clear();
        vfd_gui_cancel_long_text();
        vfd_gui_stop();
    } else {
        style_page = STYLE_DEFAULT;
        vfd_gui_init();
        rgb_setup();
    }
    power = state;
}

/*
 闹钟处理
*/
void alarm_handle(u8 state) {
    // 处理状态
    static u8 handle_state = 1;
    if (handle_state) {
        // 已处理
        handle_state = 0;
        task_time_refresh.detach();
        vfd_gui_set_text("alarm.");
        for (size_t i = 0; i < 10; i++) {
            delay(350);
            buzzer_play_di(100);
        }
        // 重置到待处理
        handle_state = 0;
    }
}

/**
 * 计数器处理
 */
void countdown_handle(u8 state, u8 hour, u8 min, u8 sec) {
    countdounw = state;
    if (countdounw) {
        task_time_refresh.detach();
        vfd_gui_cancel_long_text();
        time_str.clear();
        // 拼接时间字符串格式： HH:mm:ss
        time_str += (hour < 10 ? "0" : "");
        time_str += hour;
        time_str += (min < 10 ? "0" : "");
        time_str += min;
        time_str += (sec < 10 ? "0" : "");
        time_str += sec;
        vfd_gui_set_text(time_str.c_str());
        vfd_gui_set_icon(ICON_REC, 1);
        if (WiFi.isConnected()) {
            vfd_gui_set_icon(ICON_WIFI | vfd_gui_get_save_icon(), 0);
        }
    } else {
        for (size_t i = 0; i < 3; i++) {
            delay(200);
            buzzer_play_di(100);
        }
    }
}
