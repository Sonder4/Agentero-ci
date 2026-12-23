---
name: bump
description: >-
  Upgrade Agentero application, desktop, CLI, and release versions together.
  Use when changing the project version or preparing a release.
---

# Version Bump

升级 Agentero 的应用版本，并确保桌面安装包、CLI 和发布 tag 使用同一个版本号。

## 用法

选择此 Skill 后提供目标版本，例如 `0.1.3` 或 `0.1.3-beta.1`。

## 执行规则

1. 读取当前工作区状态和所有版本来源。不要丢弃或覆盖与版本升级无关的用户改动。
2. 校验目标版本是合法的 SemVer；版本参数缺失或不明确时停止并请求明确版本。
3. 同步修改以下字段：
   - `package.json` 的 `version`。
   - `src-tauri/tauri.conf.json` 的 `version`。
   - `src-tauri/ios-project.yml` 的 `CFBundleShortVersionString` 与 `CFBundleVersion`。

   各 crate 的 `Cargo.toml` 固定为 `0.0.0`，由 `crates/app_version.rs` 在编译时读取 `tauri.conf.json`。`crates/agentero-plugin-host`、`patches/` 有独立版本，不跟着升。

   Android 不需要手动修改：`tauri android build` 会从 `tauri.conf.json` 的 `version` 重新生成 `src-tauri/gen/android/app/tauri.properties`（gitignored）中的 `versionName` 与 `versionCode`。
4. 检查以上字段全部等于目标版本，并运行 `cargo run -p agentero-cli -- --version`，输出必须是目标版本。
5. 检查 `AGENTS.md` 和 `docs/test/release.md` 中的发布规则仍与实现一致；只有规则变化时才修改文档，不要伪造版本说明或变更日志。
6. 运行适合当前环境的前端类型检查或构建检查。
7. 输出修改文件、验证结果和下一步建议。除非用户明确要求，不创建 commit、tag、Release 或 push。

## 发布前约束

版本 bump 必须先作为独立提交完成，之后才能创建 `v<version>` tag。tag 去掉 `v` 后必须与所有上述版本字段一致。
