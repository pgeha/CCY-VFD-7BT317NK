#ifndef __VFD_LINK_H
#define __VFD_LINK_H

#include <Arduino.h>
#include <ESP8266WebServer.h>
#include <constant.h>

#define VFD_LINK_UDP_PORT 4210
#define VFD_LINK_FW_VERSION "3.1.0-esp07s"
#define VFD_LINK_MAX_AGENTS 8

typedef struct {
    void (*set_brightness)(u8 level);
    u8 (*get_brightness)(void);
    void (*set_power)(u8 on);
    u8 (*get_power)(void);
    void (*set_page)(u8 page);
    u8 (*get_page)(void);
    void (*on_resume_clock)(void);
} VfdLinkCallbacks;

/**
 * 初始化通信层（串口命令监听 + 回调注册）
 */
void vfd_link_init(const VfdLinkCallbacks* callbacks);

/**
 * 启动网络通信（UDP 4210 + mDNS），Wi-Fi 连接后调用
 */
void vfd_link_start_net(void);

/**
 * 停止网络通信，Wi-Fi 断开或关机时调用
 */
void vfd_link_stop_net(void);

/**
 * 注册 HTTP /api/info 和 /api/cmd 端点
 */
void vfd_link_register_http(ESP8266WebServer* server);

/**
 * 主循环非阻塞轮询（处理串口、UDP、mDNS、会话超时和刷新渲染）
 */
void vfd_link_loop(void);

/**
 * 当前是否处于上位机直推或 AI Harness 状态接管模式
 */
bool vfd_link_is_active(void);

/**
 * 立即清除所有直推覆盖与 AI 会话状态，恢复默认时钟显示
 */
void vfd_link_clear_all(void);

/**
 * 获取当前活跃 AI 会话数量
 */
u8 vfd_link_active_agent_count(void);

#endif
