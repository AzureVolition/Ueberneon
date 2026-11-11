'use strict';

// MathJax sidecar — LaTeX in, SVG out, one JSON object per line.
//
// Spawned by `ueberneon-math` (see `crates/math/src/lib.rs`). Protocol:
//
//   in : {"id":"7","tex":"\\det(A-\\lambda I)=0","display":true,"size_px":16}
//   out: {"id":"7","ok":true,"svg":"<svg …>…</svg>","width_px":88.5,"height_px":12.3}
//        {"id":"7","ok":false,"error":"…"}
//
// The first line is always a handshake: {"ready":true,"mathjax":"3.2.2"} or
// {"ready":false,"error":"…"} followed by exit.
//
// `argv[2]` is the module root holding `node_modules/mathjax-full`. It is
// printed by `scripts/setup-math.sh`; without it the app renders LaTeX source
// as text instead of formulas.

const path = require('path');
const readline = require('readline');

const moduleRoot = process.argv[2] || '';

// Resolve MathJax from the module root, not from wherever this script sits: the
// script is written into the workspace cache dir, the package lives elsewhere.
function req(spec) {
  const candidates = moduleRoot
    ? [path.join(moduleRoot, 'node_modules', spec), spec]
    : [spec];
  let lastError;
  for (const candidate of candidates) {
    try {
      return require(candidate);
    } catch (error) {
      lastError = error;
    }
  }
  throw lastError;
}

function ready(payload) {
  process.stdout.write(JSON.stringify(payload) + '\n');
}

let mathjax;
let TeX;
let SVG;
let liteAdaptor;
let RegisterHTMLHandler;
let AllPackages;
let version = 'unknown';

try {
  req('mathjax-full/js/util/entities/all.js');
  ({ mathjax } = req('mathjax-full/js/mathjax.js'));
  ({ TeX } = req('mathjax-full/js/input/tex.js'));
  ({ SVG } = req('mathjax-full/js/output/svg.js'));
  ({ liteAdaptor } = req('mathjax-full/js/adaptors/liteAdaptor.js'));
  ({ RegisterHTMLHandler } = req('mathjax-full/js/handlers/html.js'));
  ({ AllPackages } = req('mathjax-full/js/input/tex/AllPackages.js'));
  version = req('mathjax-full/package.json').version;
} catch (error) {
  ready({ ready: false, error: `未找到 MathJax：${error.message}` });
  process.exit(0);
}

const adaptor = liteAdaptor();
RegisterHTMLHandler(adaptor);
const document = mathjax.document('', {
  InputJax: new TeX({
    packages: AllPackages,
    // Default MathJax renders broken LaTeX as red text. That would reach the
    // reader as an unreadable smear; throwing lets the caller fall back to the
    // LaTeX source, which is at least diagnosable.
    formatError: (_jax, error) => {
      throw error;
    },
  }),
  OutputJax: new SVG({ fontCache: 'local' }),
});

// MathJax writes `width="15.973ex"` and a viewBox in thousandths of an em.
// SVG renderers (including the one inside GPUI) treat `ex` inconsistently, so
// rewrite both attributes to pixels for the requested font size.
const EM_PER_VIEWBOX_UNIT = 0.001;

function toPixels(html, sizePx, color) {
  const start = html.indexOf('<svg');
  const end = html.lastIndexOf('</svg>');
  if (start < 0 || end < 0) {
    throw new Error('MathJax 输出里没有 svg 元素');
  }
  let svg = html.slice(start, end + '</svg>'.length);

  // MathJax does not fail on unparsable LaTeX — it paints the offending source
  // in red. Red is reserved for errors in its SVG output, so treat it as one and
  // let the caller keep the LaTeX text instead of showing a red smear.
  if (svg.includes('fill="red"') || svg.includes('merror')) {
    throw new Error('LaTeX 无法解析');
  }

  const viewBox = /viewBox="([^"]+)"/.exec(svg);
  if (!viewBox) {
    throw new Error('MathJax 输出的 svg 缺少 viewBox');
  }
  const parts = viewBox[1].trim().split(/[\s,]+/).map(Number);
  if (parts.length !== 4 || parts.some((n) => !Number.isFinite(n))) {
    throw new Error(`无法解析 viewBox: ${viewBox[1]}`);
  }
  const widthPx = parts[2] * EM_PER_VIEWBOX_UNIT * sizePx;
  const heightPx = parts[3] * EM_PER_VIEWBOX_UNIT * sizePx;

  // Keep baseline information out of the SVG: it is a standalone image now.
  svg = svg.replace(/\sstyle="[^"]*"/, '');
  // MathJax paints with `currentColor`, which resolves to black in most SVG
  // renderers regardless of the app theme. Bake the theme colour in instead.
  svg = svg.split('currentColor').join(color);
  svg = svg.replace(/\swidth="[^"]*"/, ` width="${widthPx.toFixed(2)}px"`);
  svg = svg.replace(/\sheight="[^"]*"/, ` height="${heightPx.toFixed(2)}px"`);
  return { svg, widthPx, heightPx };
}

function convert(request) {
  const sizePx = Number(request.size_px) > 0 ? Number(request.size_px) : 16;
  // MathJax throws on input it cannot parse; the caller keeps the LaTeX source
  // in that case, which is strictly better than an empty box.
  const node = document.convert(String(request.tex || ''), {
    display: Boolean(request.display),
  });
  const color = typeof request.color === 'string' && request.color ? request.color : '#000000';
  const { svg, widthPx, heightPx } = toPixels(adaptor.outerHTML(node), sizePx, color);
  return {
    id: request.id,
    ok: true,
    svg,
    width_px: Number(widthPx.toFixed(2)),
    height_px: Number(heightPx.toFixed(2)),
  };
}

ready({ ready: true, mathjax: version });

const lines = readline.createInterface({ input: process.stdin });
lines.on('line', (line) => {
  const trimmed = line.trim();
  if (!trimmed) {
    return;
  }
  let request;
  try {
    request = JSON.parse(trimmed);
  } catch (error) {
    ready({ id: null, ok: false, error: `请求不是 JSON: ${error.message}` });
    return;
  }
  let response;
  try {
    response = convert(request);
  } catch (error) {
    response = { id: request.id, ok: false, error: String(error.message || error) };
  }
  ready(response);
});
