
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
 * @Blog: saisaiwa.com
 * @Author: ccy
 * @Date: 2023-08-21 14:57:56
 * @LastEditTime: 2023-08-22 16:29:47
 */
#ifndef __CONSTANT_H
#define __CONSTANT_H

// 是否开启debug模式打印日志,不需要请注释掉
// #define DEBUG

// 默认适配原版开源硬件（CCY V3: ESP-12S, GPIO13 20kHz 灯丝, GR1 图标 + GR2~GR7 字符, 三按键, WS2812B RGB, GPIO2 蜂鸣器）
// 如需适配 ESP-07S 7 位成品板（GPIO2 21kHz 交流灯丝, GR1~GR6 字符 + GR7 图标, 双按键, GPIO15 单色 LED），请取消下方注释或切换至 board/esp07s-7dig 分支：
// #define BOARD_ESP07S_7DIG

// 按键PIN脚
#ifdef BOARD_ESP07S_7DIG
#define KEY1 5  // MODE / FN（短按切页，长按2秒重置WiFi）
#define KEY2 4  // BRIGHT（短按循环切换亮度 0~7）
#else
#define KEY1 5
#define KEY2 4
#define KEY3 2
#endif


/**
 * G1动画帧率
 */
#define G1_ANNO_FRAME 190

/**
 * RGB帧率
 */
#define RGB_ANNO_FRAME 10

/**
 * VFD时间刷新帧率
 */
#define VFD_TIME_FRAME 500

/**
 * 显示样式
 */
#define STYLE_DEFAULT 0   // 默认时间
#define STYLE_CUSTOM_1 1  // 长文字滚动
#define STYLE_CUSTOM_2 2  // WIFI的IP地址

#define NTP3 "ntp.ntsc.ac.cn"
// #define NTP2 "cn.ntp.org.cn"
// #define NTP1 "ntp.tuna.tsinghua.edu.cn"
#endif