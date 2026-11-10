#!/usr/bin/env bash
# 启动 Uberneon 桌面端（GPUI Kit 三栏知识工作台）。
#
# 用法：
#   scripts/dev-desktop.sh            # 启动
#   scripts/dev-desktop.sh a.pdf      # 指定材料 PDF
#
# 为什么需要这个脚本：cargo 必须在含 Cargo.toml 的目录（或祖先）里运行，
# 在 $HOME 直接执行 `cargo run -p ueberneon-desktop` 会报
# "could not find `Cargo.toml` in `/Users/...` or any parent directory"。
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

if [ "$#" -gt 0 ]; then
    # 显式 `--` 分隔，保证参数一定交给程序而不是 cargo。
    cargo run -p ueberneon-desktop -- "$@"
else
    cargo run -p ueberneon-desktop
fi
