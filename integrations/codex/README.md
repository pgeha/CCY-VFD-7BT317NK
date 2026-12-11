# OpenAI Codex CLI 接入 VFD 实时状态配置指南

将以下内容合并到 `~/.codex/config.toml`（Windows 路径：`C:\Users\<用户名>\.codex\config.toml`）。

## 方式 1：启用 Codex Hooks（推荐，支持思考 / 工具 / 等待审批 `CDX WT` / 完成）

```toml
[features]
codex_hooks = true

[[hooks.SessionStart]]
command = ["C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe", "--source", "codex", "--event", "SessionStart", "--hook"]

[[hooks.UserPromptSubmit]]
command = ["C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe", "--source", "codex", "--event", "UserPromptSubmit", "--hook"]

[[hooks.PostToolUse]]
matcher = "*"
command = ["C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe", "--source", "codex", "--event", "PostToolUse", "--hook"]

[[hooks.PermissionRequest]]
command = ["C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe", "--source", "codex", "--event", "PermissionRequest", "--hook"]

[[hooks.Stop]]
command = ["C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe", "--source", "codex", "--event", "Stop", "--hook"]
```

## 方式 2：仅用 Codex `notify`（任务结束提醒 `CDX OK`）

```toml
notify = ["C:/Users/<USER>/.gemini/config/plugins/vfd-status/bin/vfd-emit.exe", "--source", "codex", "--hook"]
```

## 显示效果
- 运行中：`CDX RN` / `CDX SH` / `CDX ED` + 左侧 G6 动画 + `3D` 图标 + 状态灯常亮
- 等待审批（`PermissionRequest`）：`CDX WT` + `REC` 图标快闪 + 状态灯快闪（最高优先级！）
- 完成：`CDX OK`（5 秒后自动恢复时钟）
