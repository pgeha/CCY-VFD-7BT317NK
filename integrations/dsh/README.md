# DeepSeek Harness (DSH) 接入 VFD 实时状态配置指南

DSH 基于 Cordis 插件内核，同时提供 `dsh-hooks-codex` / `dsh-hooks-claude-code` 桥接插件，因此支持两种接入方式：

## 方式 1：使用本目录提供的原生 Cordis 插件（推荐，零子进程开销，直接发 UDP）

将 [vfd-status-plugin.ts](./vfd-status-plugin.ts) 挂载到你的 DSH 配置中，插件直接通过 Node `dgram` 向本机 `vfd-desktop`（`127.0.0.1:47890`）发包，若上位机未启动则自动回退直发 VFD 设备 UDP（`192.168.6.173:4210`）。

## 方式 2：通过 `dsh-hooks-codex` / `dsh-hooks-claude-code` 桥接调用 `vfd-emit.exe`

```json
{
  "hooks": {
    "SessionStart": [{ "command": "C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe --source dsh --event SessionStart --hook" }],
    "PostToolUse": [{ "matcher": "*", "command": "C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe --source dsh --event PostToolUse --hook" }],
    "PermissionRequest": [{ "command": "C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe --source dsh --event PermissionRequest --hook" }],
    "Stop": [{ "command": "C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe --source dsh --event Stop --hook" }]
  }
}
```
