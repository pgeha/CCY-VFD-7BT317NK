/***********************************************************************************************
 * 版权声明：
 * 本源代码的版权归 [saisaiwa] 所有。
 *
 * 未经版权所有者明确授权，不得将本代码的任何部分用于商业用途，包括但不限于出售、出租、许可或发布。
 * 仅限个人学习、研究、非盈利性用途下使用。如果您有其他用途的需求，请联系 [yustart@foxmail.com] 进行授权。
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
 * @Date: 2023-07-12 14:14:04
 * @LastEditTime: 2023-08-21 23:53:01
 */
#include "gui.h"

u8 lightOff = 1;    // 背光开关
u8 lightLevel = 7;  // 感知均匀亮度级别 (1~7)

// ============================================================================
// 7 档感知均匀亮度曲线（基于 CIE L* / 对数人眼感知模型）
//
// PT6315 原生 Command 4 的 8 个硬件脉宽严重非均匀：
//   HW 0=1/16, 1=2/16, 2=4/16, [断崖跳变] 3=10/16, 4=11/16, 5=12/16, 6=13/16, 7=14/16
// 本表结合 5 个原生硬件档 + 2 个 50/50 高频帧间抖动档（~116 Hz，超过人眼临界闪光融合频率），
// 使 1~7 档的 CIE L* 感知亮度近似等步进增长（ΔL* ≈ 10~15 / 档，物理亮度约 1.4x~2.0x / 档）：
//   Lv 1:  0.5/16 ( 3.1%, L*= 22.2)  OFF <-> HW0(1/16)  1:1 抖动（极暗夜灯）
//   Lv 2:  1.0/16 ( 6.3%, L*= 32.1)  原生 HW0 (1/16)
//   Lv 3:  2.0/16 (12.5%, L*= 44.6)  原生 HW1 (2/16)
//   Lv 4:  4.0/16 (25.0%, L*= 60.4)  原生 HW2 (4/16)
//   Lv 5:  7.0/16 (43.8%, L*= 76.1)  HW2(4/16) <-> HW3(10/16) 1:1 抖动（填补硬件断崖）
//   Lv 6: 10.0/16 (62.5%, L*= 87.7)  原生 HW3 (10/16)
//   Lv 7: 14.0/16 (87.5%, L*=100.0)  原生 HW7 (14/16)
// ============================================================================
struct VfdBrightnessSpec {
    u8 on_lo;   // 低态开关 (0=OFF, 1=ON)
    u8 hw_lo;   // 低态 PT6315 硬件档 (0~7)
    u8 on_hi;   // 高态开关
    u8 hw_hi;   // 高态 PT6315 硬件档 (0~7)
    u8 num;     // 抖动占空分子 (0 表示纯硬件档，无需抖动)
    u8 den;     // 抖动占空分母
};

static const VfdBrightnessSpec BRIGHTNESS_CURVE[7] = {
    {0, 0, 1, 0, 1, 2},  // Lv 1: 0.5/16 (OFF <-> 1/16, 1/2)
    {1, 0, 1, 0, 0, 1},  // Lv 2: 1.0/16 (HW 0)
    {1, 1, 1, 1, 0, 1},  // Lv 3: 2.0/16 (HW 1)
    {1, 2, 1, 2, 0, 1},  // Lv 4: 4.0/16 (HW 2)
    {1, 2, 1, 3, 1, 2},  // Lv 5: 7.0/16 (4/16 <-> 10/16, 1/2)
    {1, 3, 1, 3, 0, 1},  // Lv 6: 10.0/16 (HW 3)
    {1, 7, 1, 7, 0, 1},  // Lv 7: 14.0/16 (HW 7)
};

// PT6315 7位帧扫描周期约 3.6~4.4ms (225~280Hz)，4300us 半周期对应 ~116Hz 交替，
// 在 R_osc=82K~100K 全容差区间内均远离低频拍频并高于人眼 CFF。
static const u32 DITHER_TICK_US = 4300;
static u8 g_dither_acc = 0;
static u8 g_cur_hw_on = 1;
static u8 g_cur_hw_val = 7;
static u32 g_last_dither_us = 0;

static inline const VfdBrightnessSpec& get_brightness_spec() {
    u8 idx = (lightLevel >= 1 && lightLevel <= 7) ? (lightLevel - 1) : 6;
    return BRIGHTNESS_CURVE[idx];
}

static void sync_hw_light_from_level() {
    const VfdBrightnessSpec& sp = get_brightness_spec();
    g_dither_acc = 0;
    g_last_dither_us = micros();
    if (!lightOff) {
        g_cur_hw_on = 0;
        g_cur_hw_val = sp.hw_lo;
    } else if (sp.num == 0) {
        g_cur_hw_on = sp.on_lo;
        g_cur_hw_val = sp.hw_lo;
    } else {
        g_cur_hw_on = sp.on_hi;
        g_cur_hw_val = sp.hw_hi;
    }
    ptSetDisplayLight(g_cur_hw_on, g_cur_hw_val);
}

static void apply_current_hw_light() {
    if (!lightOff) {
        ptSetDisplayLight(0, g_cur_hw_val);
    } else {
        ptSetDisplayLight(g_cur_hw_on, g_cur_hw_val);
    }
}

void vfd_gui_brightness_tick() {
    if (!lightOff) {
        return;
    }
    const VfdBrightnessSpec& sp = get_brightness_spec();
    if (sp.num == 0) {
        return;
    }
    u32 now_us = micros();
    u32 elapsed = (u32)(now_us - g_last_dither_us);
    if (elapsed < DITHER_TICK_US) {
        return;
    }
    if (elapsed >= DITHER_TICK_US * 2) {
        g_last_dither_us = now_us;
    } else {
        g_last_dither_us += DITHER_TICK_US;
    }

    g_dither_acc += sp.num;
    u8 next_on, next_val;
    if (g_dither_acc >= sp.den) {
        g_dither_acc -= sp.den;
        next_on = sp.on_hi;
        next_val = sp.hw_hi;
    } else {
        next_on = sp.on_lo;
        next_val = sp.hw_lo;
    }
    if (next_on != g_cur_hw_on || next_val != g_cur_hw_val) {
        g_cur_hw_on = next_on;
        g_cur_hw_val = next_val;
        ptSetDisplayLight(g_cur_hw_on, g_cur_hw_val);
    }
}

static volatile u8 long_cancel_flag = 0;

static void delay_with_dither(u32 ms) {
    u32 start = millis();
    while ((u32)(millis() - start) < ms) {
        if (long_cancel_flag) {
            return;
        }
        vfd_gui_brightness_tick();
        delayMicroseconds(400);
        yield();
    }
}

u8 mh1, mh2;  // 冒号1、2

// 记录当前设置单独ICON的值
u32 current_icon_flag = 0;
u32 save_icon = 0;

void vfd_gui_init() {
    // 初始化GPIO
    ptInitGPIO();
    pinMode(PWM_PIN, OUTPUT);
    // 设置PWM的频率(Hz)与8位占空比范围(0~255)
    analogWriteRange(255);
    analogWriteFreq(PWM_FREQ_HZ);
    analogWrite(PWM_PIN, PWM_DUTY_VAL);
    delay(10);
    // VFD Setting: 7DIG 21SEG
    setModeWirteDisplayMode(0);  // command2
    setDisplayMode(3);           // command1
    vfd_gui_clear();
    sync_hw_light_from_level();
}

void vfd_gui_stop() {
    vfd_gui_clear();
    current_icon_flag = 0;
    mh1 = 0;
    mh2 = 0;
    digitalWrite(PWM_PIN, LOW);
}

void vfd_gui_clear() {
    u8 clearBuf[21];
    memset(clearBuf, 0x00, sizeof(clearBuf));
    setModeWirteDisplayMode(0);               // command2
    sendDigAndData(0, clearBuf, 21);          // command3
    apply_current_hw_light();                 // command4
}

void vfd_gui_set_one_text(size_t index, char oneChar) {
    if (index < 1 || index > VFD_DIG_LEN) {
        return;
    }
    setModeWirteDisplayMode(0);  // command2
    u32 buf = gui_get_font(oneChar);
    uint8_t arr[3];
    arr[0] = (buf >> 16) & 0xFF;
    arr[1] = (buf >> 8) & 0xFF;
    arr[2] = buf & 0xFF;
#ifdef BOARD_ESP07S_7DIG
    sendDigAndData((index - 1) * 3, arr, 3);  // GR1~GR6 -> 0x00..0x0F
#else
    sendDigAndData(index * 3, arr, 3);        // command3
#endif
    apply_current_hw_light();                 // command4
}

void vfd_gui_set_icon(u32 buf, u8 is_save_state) {
    if (current_icon_flag == buf) {
        // 过滤重复提交
        return;
    }
    uint8_t arr[3];
    arr[0] = (buf >> 16) & 0xFF;
    arr[1] = (buf >> 8) & 0xFF;
    arr[2] = buf & 0xFF;
    setModeWirteDisplayMode(0);               // command2
#ifdef BOARD_ESP07S_7DIG
    sendDigAndData(18, arr, 3);               // GR7 (0xD2) = G6 图标与左侧点阵
#else
    sendDigAndData(0, arr, 3);                // command3
#endif
    apply_current_hw_light();                 // command4
    if (is_save_state) {
        save_icon = buf;
    }
    current_icon_flag = buf;
}

u32 vfd_gui_get_save_icon(void) {
    return save_icon;
}

u8 vfd_gui_set_text(const char* string) {
    size_t str_len = strlen(string);
    if (str_len > VFD_DIG_LEN) {
        str_len = VFD_DIG_LEN;
    }
    static u8 data[18];
    memset(data, 0, sizeof(data));
    size_t index = 0;
    for (size_t i = 0; i < str_len; i++) {
        if (string[i] && string[i] != '\0') {
            u32 buf = gui_get_font(string[i]);
            data[index++] = (buf >> 16) & 0xFF;
            data[index++] = (buf >> 8) & 0xFF;
            data[index++] = buf & 0xFF;
        }
    }
    // 分号的处理
    if (str_len >= 2) {
        mh1 = data[5];
    } else {
        mh1 = 0;
    }
    if (str_len >= 4) {
        mh2 = data[11];
    } else {
        mh2 = 0;
    }
    setModeWirteDisplayMode(0);               // command2
#ifdef BOARD_ESP07S_7DIG
    sendDigAndData(0, data, 18);              // GR1~GR6 (0x00..0x11), 不覆盖 GR7(0x12..0x14)
#else
    sendDigAndData(3, data, 18);              // command3
#endif
    apply_current_hw_light();                 // command4
    return 1;
}

void vfd_gui_set_bck(u8 onOff) {
    lightOff = onOff ? 1 : 0;
    sync_hw_light_from_level();
}

/**
 * 设置感知均匀亮度等级 1~7（0 自动夹紧至 1）
 */
void vfd_gui_set_blk_level(size_t level) {
    if (level < 1) {
        level = 1;
    } else if (level > 7) {
        level = 7;
    }
    lightLevel = (u8)level;
    sync_hw_light_from_level();
}

static void vfd_set_maohao(u8 address, u8 buf) {
    setModeWirteDisplayMode(1);               // command2
    sendDigAndData(address, &buf, 1);         // command3
    apply_current_hw_light();                 // command4
}

void vfd_gui_set_maohao1(u8 open) {
    u8 command = open ? mh1 | 0x10 : mh1;
#ifdef BOARD_ESP07S_7DIG
    vfd_set_maohao(0x05, command);
#else
    vfd_set_maohao(0x08, command);
#endif
}
void vfd_gui_set_maohao2(u8 open) {
    u8 command = open ? mh2 | 0x10 : mh2;
#ifdef BOARD_ESP07S_7DIG
    vfd_set_maohao(0x0B, command);
#else
    vfd_set_maohao(0x0E, command);
#endif
}

/**
 * 循环滚动展示所有文字,可显示任意长字符内容
 * @param string 要展示的内容字符串
 * @param delay_ms 循环展示刷新频率单位 Ms
 * @param loop_count 循环播放的次数
 **/
void vfd_gui_set_long_text(const char* string,
                           u32 delay_ms,
                           size_t loop_count) {
    long_cancel_flag = 0;
    // 刷新的页码数
    size_t pageSize = 1;
    size_t str_len = strlen(string);
    size_t arr_len;
    // 如果大于6满整屏不够显示的
    if (str_len > VFD_DIG_LEN) {
        pageSize += (str_len - VFD_DIG_LEN);
        // pageSize += 5;是渐渐消失需要的页码数量 总数6-1
        pageSize += VFD_DIG_LEN - 1;
    } else {
        // 足够显示或者不满屏幕 str_len - 1;是渐渐消失需要的页码数量
        pageSize += str_len - 1;
    }
    // 正向渐出+动画渐出清屏+反向渐入+反向清屏
    pageSize += loop_count > 1 ? (str_len + VFD_DIG_LEN) : 0;
    arr_len = pageSize * (VFD_DIG_LEN + 1);  //+1是没每一页末尾添加\0
    // 分配内存
    char* buf = (char*)malloc(arr_len * sizeof(char));
    char* zreo_point = buf;
    char* second_point;
    if (buf == NULL) {
        printf("分配内存失败");
        return;
    }
    // 初始化数组
    memset(buf, ' ', arr_len * sizeof(char));

    // 正向渐出至消失 <-xxxxx
    for (size_t i = 0; i < str_len; i++) {
        memcpy(buf, string + i, VFD_DIG_LEN * sizeof(char));
        buf += VFD_DIG_LEN;
        *buf = '\0';
        buf++;
    }

    // xxxxxx<-
    // 如果循环次数大于1次就初始化动画效果所需要的数据
    if (loop_count > 1) {
        second_point = buf;
        for (size_t i = 0; i < str_len; i++) {
            if (i != 0) {
                memcpy(buf, (buf - VFD_DIG_LEN),
                       (VFD_DIG_LEN - 1) * sizeof(char));
            }
            // 6-1 = 5
            buf += VFD_DIG_LEN - 1;
            *buf = string[i];
            buf++;
            *buf = '\0';
            buf++;
        }
        // 完全渐出
        for (size_t i = 0; i < VFD_DIG_LEN - 1; i++) {
            memcpy(buf, (buf - VFD_DIG_LEN), (VFD_DIG_LEN - 1) * sizeof(char));
            buf += VFD_DIG_LEN - 1;
            *buf = ' ';
            buf++;
            *buf = '\0';
            buf++;
        }
    }

    // 输出
    // 将buf指针位置重新赋值到初始值
    buf = zreo_point;
    for (size_t i = 0; i < pageSize; i++) {
        if (long_cancel_flag) {
            free(zreo_point);
            zreo_point = NULL;
            buf = NULL;
            second_point = NULL;
            return;
        }
        if (vfd_gui_set_text(buf)) {
            delay_with_dither(delay_ms);
        }
        buf += VFD_DIG_LEN + 1;
    }
    // loop_count大于2的时候开始根据loop_count的数量-2循环到截止.
    if (loop_count > 2 && second_point) {
        for (size_t i = 0; i < loop_count - 2; i++) {
            buf = second_point;
            while (buf && *buf != '\0') {
                if (long_cancel_flag) {
                    free(zreo_point);
                    zreo_point = NULL;
                    buf = NULL;
                    second_point = NULL;
                    return;
                }
                if (vfd_gui_set_text(buf)) {
                    delay(delay_ms);
                }
                buf += VFD_DIG_LEN + 1;
            }
        }
    }

    // 释放内存空间
    free(zreo_point);
    zreo_point = NULL;
    buf = NULL;
    second_point = NULL;
    vfd_gui_clear();
}

/**
 * G1动画播放
 */
void vfd_gui_anno_for_g1(u8 isAuto) {
    static size_t anno_frame = 0;
    static const u32 anno_arr[] = {
        ICON_G1_STYLE_4, ICON_G1_STYLE_5, ICON_G1_STYLE_6,
        ICON_G1_STYLE_1, ICON_G1_STYLE_2, ICON_G1_STYLE_3,
        ICON_G1_STYLE_7, ICON_G1_STYLE_8, ICON_G1_STYLE_9};
    if (isAuto) {
        anno_frame = 0;
        for (size_t i = 0; i < 9; i++) {
            delay(100);
            u32 anno = anno_arr[i];
            vfd_gui_set_icon(anno | current_icon_flag, 0);
        }
    } else {
        anno_frame++;
        if (anno_frame >= 9) {
            anno_frame = 0;
        }
        u32 anno = anno_arr[anno_frame];
        vfd_gui_set_icon(anno | current_icon_flag, 0);
    }
}

void IRAM_ATTR vfd_gui_cancel_long_text() {
    long_cancel_flag = 1;
}