#!/usr/bin/env bash
# One-time setup for formula rendering: installs MathJax where the sidecar
# expects it (~/.ueberneon/knowledge-os/sidecars/math/node_modules).
#
# Math rendering is optional. Without this, the reader shows the LaTeX source
# instead of typeset formulas — the app is fully usable, just uglier.
set -euo pipefail

ROOT="${UEBERNEON_MATH_ROOT:-$HOME/.ueberneon/knowledge-os/sidecars/math}"
VERSION="${UEBERNEON_MATHJAX_VERSION:-3.2.2}"

if ! command -v node >/dev/null 2>&1; then
    echo "找不到 node。公式渲染需要 Node.js 18+；跳过则页面里显示 LaTeX 原文。" >&2
    exit 1
fi

mkdir -p "$ROOT"
cd "$ROOT"

if [ ! -f package.json ]; then
    printf '{"name":"ueberneon-math-sidecar","private":true}\n' > package.json
fi

echo "安装 mathjax-full@$VERSION 到 $ROOT …"
npm install --no-audit --no-fund --silent "mathjax-full@$VERSION"

if [ ! -d "$ROOT/node_modules/mathjax-full" ]; then
    echo "安装后仍找不到 node_modules/mathjax-full" >&2
    exit 1
fi

echo "完成。MathJax 已就位：$ROOT"
echo "验证：cargo test -p ueberneon-math -- --ignored"
