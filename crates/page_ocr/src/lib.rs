// ── 页面 OCR 后端 ──
//
// 与 formula_ocr 同构的 manifest 驱动本地 ONNX 页面 OCR:
// PaddleOCR PP-OCRv4 风格(det + 可选 cls + rec)。用户下载模型包后放到
// ~/.ueberneon/page-ocr-models/<模型名>/ 即可被发现;未配置时
// `backend_arc()` 返回 NotConfigured,上层保持纯扫描页(不阻塞阅读)。
//
// 产出两种落盘数据:
//   - <书目录>/ocr/<NNNN>.json   词级 OverlayLine(阅读器透明选区)
//   - <书目录>/pages/NNNN.md     知识库文本(与 PDFium 提取管线同构)

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use image::{DynamicImage, RgbImage};
use ort::session::Session;
use serde::{Deserialize, Serialize};

mod onnx_runtime;

/// 并行推理会话池大小(与设置允许的最大 worker 数一致)。
const SESSION_POOL_SIZE: usize = 4;
// ── 错误类型 ──

#[derive(Debug, Clone)]
pub enum PageOcrError {
    NotConfigured(String),
    Io(String),
    Json(String),
    Ort(String),
    Decode(String),
    Ocr(String),
}

impl std::fmt::Display for PageOcrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PageOcrError::NotConfigured(m) => write!(f, "{m}"),
            PageOcrError::Io(m) => write!(f, "IO 错误:{m}"),
            PageOcrError::Json(m) => write!(f, "配置解析错误:{m}"),
            PageOcrError::Ort(m) => write!(f, "ONNX Runtime 错误:{m}"),
            PageOcrError::Decode(m) => write!(f, "解码错误:{m}"),
            PageOcrError::Ocr(m) => write!(f, "OCR 错误:{m}"),
        }
    }
}

impl std::error::Error for PageOcrError {}

// ── 识别结果(归一化坐标,原点左上,0..1) ──

/// 一行 OCR 文本及其外接盒。
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// 页面 OCR 后端接口(后续可替换视觉 LLM 等实现)。
pub trait PageOcrBackend: Send + Sync {
    /// 输入 RGBA 页面图像,返回归一化坐标(0..1)的文本行。
    fn recognize_page_rgba(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<OcrLine>, PageOcrError>;
}

// ── 模型发现与后端缓存 ──

#[derive(Debug, Clone)]
pub struct DiscoveredModel {
    pub name: String,
    pub dir: PathBuf,
}

fn configured_model_dir() -> Option<PathBuf> {
    if let Ok(dir) = env::var("UEBERNEON_PAGE_OCR_DIR") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    // 新应用没有 settings 模块：默认模型目录下第一个带 manifest 的模型即当前模型。
    let home = env::var("HOME").ok()?;
    let root = PathBuf::from(home)
        .join(".ueberneon")
        .join("page-ocr-models");
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if dir.join("manifest.json").is_file() {
            return Some(dir);
        }
    }
    None
}

/// 扫描本地页面 OCR 模型目录:
/// - `~/.ueberneon/page-ocr-models/*/`(主目录,拖入即用)
/// - `$CARGO_HOME/ueberneon-page-ocr/*/`(导出脚本缓存,兼容)
/// - `UEBERNEON_PAGE_OCR_DIR`(若设置)
pub fn discover_models() -> Vec<DiscoveredModel> {
    let mut roots = Vec::new();
    if let Ok(home) = env::var("HOME") {
        roots.push(
            PathBuf::from(home)
                .join(".ueberneon")
                .join("page-ocr-models"),
        );
    }
    let cargo_home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            PathBuf::from(home).join(".cargo")
        });
    roots.push(cargo_home.join("ueberneon-page-ocr"));
    if let Some(dir) = configured_model_dir() {
        roots.push(dir);
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            let manifest_path = dir.join("manifest.json");
            if !manifest_path.is_file() {
                continue;
            }
            let canonical = dir.canonicalize().unwrap_or_else(|_| dir.clone());
            if !seen.insert(canonical) {
                continue;
            }
            let name = fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .unwrap_or_else(|| {
                    dir.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("unnamed")
                        .to_string()
                });
            out.push(DiscoveredModel { name, dir });
        }
    }
    if let Some(dir) = configured_model_dir() {
        if dir.join("manifest.json").is_file() {
            let canonical = dir.canonicalize().unwrap_or_else(|_| dir.clone());
            if seen.insert(canonical) {
                let name = fs::read_to_string(dir.join("manifest.json"))
                    .ok()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
                    .unwrap_or_else(|| {
                        dir.file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("unnamed")
                            .to_string()
                    });
                out.push(DiscoveredModel { name, dir });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

struct BackendSlot {
    key: String,
    backend: Result<Arc<dyn PageOcrBackend>, PageOcrError>,
}

static BACKEND_STATE: OnceLock<Mutex<Option<BackendSlot>>> = OnceLock::new();

fn backend_key() -> String {
    match configured_model_dir() {
        Some(dir) => format!("dir:{}", dir.display()),
        None => "none".into(),
    }
}

/// 获取全局页面 OCR 后端;配置的模型目录变化后自动重新初始化。
pub fn backend_arc() -> Result<Arc<dyn PageOcrBackend>, PageOcrError> {
    let key = backend_key();
    let mut state = BACKEND_STATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if let Some(slot) = state.as_ref() {
        if slot.key == key {
            return match &slot.backend {
                Ok(b) => Ok(b.clone()),
                Err(e) => Err(e.clone()),
            };
        }
    }
    let backend = match configured_model_dir() {
        Some(dir) if dir.join("manifest.json").is_file() => {
            PaddleOcrRecognizer::load(&dir).map(|b| Arc::new(b) as Arc<dyn PageOcrBackend>)
        }
        Some(dir) => Err(PageOcrError::NotConfigured(format!(
            "模型目录缺少 manifest.json:{}",
            dir.display()
        ))),
        None => Err(PageOcrError::NotConfigured(
            "未找到页面 OCR 模型:请把包含 manifest.json / det_model.onnx / rec_model.onnx \
             / rec_dict.txt(可选 cls_model.onnx / libonnxruntime.dylib)的模型目录放到 \
             ~/.ueberneon/page-ocr-models/ 后刷新"
                .to_string(),
        )),
    };
    *state = Some(BackendSlot { key, backend });
    match state.as_ref().unwrap().backend.as_ref() {
        Ok(b) => Ok(b.clone()),
        Err(e) => Err(e.clone()),
    }
}

// ── PaddleOCR PP-OCRv4 manifest ──

fn default_rec_input_size() -> [u32; 2] {
    [48, 320]
}
fn default_cls_input_size() -> [u32; 2] {
    [48, 192]
}
fn default_mean() -> [f32; 3] {
    [0.485, 0.456, 0.406]
}
fn default_std() -> [f32; 3] {
    [0.229, 0.224, 0.225]
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
struct PaddleOcrManifest {
    format: String,
    det_model: String,
    rec_model: String,
    rec_dict: String,
    #[serde(default)]
    cls_model: Option<String>,
    #[serde(default = "default_rec_input_size")]
    rec_input_size: [u32; 2],
    #[serde(default = "default_cls_input_size")]
    cls_input_size: [u32; 2],
    #[serde(default = "default_mean")]
    mean: [f32; 3],
    #[serde(default = "default_std")]
    std: [f32; 3],
    #[serde(default = "default_det_limit")]
    det_limit_side_len: u32,
    /// "max" = 长边压到 det_limit_side_len(v4 风格);"min" = 短边不足时放大(v5/v6 风格)。
    #[serde(default = "default_det_limit_type")]
    det_limit_type: String,
    #[serde(default = "default_det_thresh")]
    det_thresh: f32,
    #[serde(default = "default_box_thresh")]
    box_thresh: f32,
    #[serde(default = "default_unclip_ratio")]
    unclip_ratio: f32,
    #[serde(default = "default_cls_thresh")]
    cls_thresh: f32,
    /// DB 后处理在找连通域前是否先做 2x2 膨胀(RapidOCR v6 默认开启)。
    #[serde(default)]
    use_dilation: bool,
    #[serde(default = "default_true")]
    use_space_char: bool,
}

fn default_det_limit() -> u32 {
    960
}
fn default_det_limit_type() -> String {
    "max".into()
}
fn default_det_thresh() -> f32 {
    0.3
}
fn default_box_thresh() -> f32 {
    0.6
}
fn default_unclip_ratio() -> f32 {
    1.5
}
fn default_cls_thresh() -> f32 {
    0.9
}

/// PP-OCRv4/v6 风格后端:det(DB) → 可选 cls(旋转分类) → rec(CTC)。
/// ort 的 `Session::run` 需要 `&mut self`,因此维护一个会话池,
/// 每个并行 worker 独占一组 det/cls/rec 会话,互不阻塞。
pub struct PaddleOcrRecognizer {
    models: Vec<Mutex<ModelSessions>>,
    next: AtomicU32,
    chars: Vec<String>,
    manifest: PaddleOcrManifest,
}

struct ModelSessions {
    det: Session,
    cls: Option<Session>,
    rec: Session,
}

impl PaddleOcrRecognizer {
    pub fn load(dir: &Path) -> Result<Self, PageOcrError> {
        let manifest_bytes = fs::read(dir.join("manifest.json"))
            .map_err(|e| PageOcrError::Io(format!("读取 manifest.json:{e}")))?;
        let manifest: PaddleOcrManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|e| PageOcrError::Json(format!("manifest:{e}")))?;
        if !matches!(
            manifest.format.as_str(),
            "paddle-ocr-v4-onnx" | "paddle-ocr-v6-onnx"
        ) {
            return Err(PageOcrError::NotConfigured(format!(
                "不支持的模型格式:{}",
                manifest.format
            )));
        }

        // ONNX Runtime:优先用模型包自带的库;没有时复用已初始化的 runtime。
        let lib_path = dir.join("libonnxruntime.dylib");
        if lib_path.is_file() {
            crate::onnx_runtime::ensure_initialized(&lib_path).map_err(PageOcrError::Ort)?;
        }

        let session_from = |name: &str| -> Result<Session, PageOcrError> {
            Session::builder()
                .map_err(|e| PageOcrError::Ort(format!("builder:{e}")))?
                .with_intra_threads(2)
                .map_err(|e| PageOcrError::Ort(format!("intra_threads:{e}")))?
                .commit_from_file(dir.join(name))
                .map_err(|e| PageOcrError::Ort(format!("commit_from_file({name:?}):{e}")))
        };
        let mut models = Vec::with_capacity(SESSION_POOL_SIZE);
        for _ in 0..SESSION_POOL_SIZE {
            let det = session_from(&manifest.det_model)?;
            let rec = session_from(&manifest.rec_model)?;
            let cls = match &manifest.cls_model {
                Some(name) => Some(session_from(name)?),
                None => None,
            };
            models.push(Mutex::new(ModelSessions { det, cls, rec }));
        }

        let dict_bytes = fs::read(dir.join(&manifest.rec_dict))
            .map_err(|e| PageOcrError::Io(format!("读取 {}:{e}", manifest.rec_dict)))?;
        let mut chars = vec![String::new()]; // CTC blank 固定为 index 0
        for line in String::from_utf8_lossy(&dict_bytes).lines() {
            let line = line.trim_end_matches('\r');
            if !line.is_empty() {
                chars.push(line.to_string());
            }
        }
        if manifest.use_space_char && !chars.iter().any(|c| c == " ") {
            chars.push(" ".to_string());
        }

        Ok(Self {
            models,
            next: AtomicU32::new(0),
            chars,
            manifest,
        })
    }

    fn normalize_bgr(&self, rgb: &RgbImage, h: u32, w: u32) -> ndarray::Array4<f32> {
        let mut input = ndarray::Array4::<f32>::zeros((1, 3, h as usize, w as usize));
        for y in 0..h {
            for x in 0..w {
                let px = rgb.get_pixel(x.min(rgb.width() - 1), y.min(rgb.height() - 1));
                let v = [px[2], px[1], px[0]]; // RGB -> BGR
                for c in 0..3 {
                    input[[0, c, y as usize, x as usize]] =
                        (v[c] as f32 / 255.0 - self.manifest.mean[c]) / self.manifest.std[c];
                }
            }
        }
        input
    }

    fn run_f32(
        session: &mut Session,
        input: ndarray::Array4<f32>,
    ) -> Result<ndarray::ArrayD<f32>, PageOcrError> {
        let tensor = ort::value::TensorRef::from_array_view(&input)
            .map_err(|e| PageOcrError::Ort(format!("tensor:{e}")))?;
        let outputs = session
            .run(ort::inputs![tensor])
            .map_err(|e| PageOcrError::Ort(format!("run:{e}")))?;
        let output = outputs
            .into_iter()
            .next()
            .map(|(_, v)| v)
            .ok_or_else(|| PageOcrError::Ort("模型无输出".into()))?;
        let tensor = output
            .downcast::<ort::value::TensorValueType<f32>>()
            .map_err(|e| PageOcrError::Ort(format!("downcast:{e}")))?;
        tensor
            .try_extract_array::<f32>()
            .map(|a| a.to_owned())
            .map_err(|e| PageOcrError::Ort(format!("output:{e}")))
    }

    /// DB 检测:返回原图坐标系(左上原点)的文本行矩形。
    fn detect(
        &self,
        rgb: &RgbImage,
        sessions: &mut ModelSessions,
    ) -> Result<Vec<DetBox>, PageOcrError> {
        let (src_w, src_h) = (rgb.width(), rgb.height());
        let limit = self.manifest.det_limit_side_len.max(32);
        let ratio = if self.manifest.det_limit_type == "min" {
            // RapidOCR v5/v6:"min" 模式把短边放大到 limit(不足时),不缩长边。
            let min_dim = src_h.min(src_w).max(1) as f64;
            if min_dim < limit as f64 {
                limit as f64 / min_dim
            } else {
                1.0
            }
        } else {
            // v4 风格:长边压到 limit,只缩不放。
            (limit as f64 / src_h.max(src_w).max(1) as f64).min(1.0)
        };
        let new_w = ((src_w as f64 * ratio).round() as u32).max(1);
        let new_h = ((src_h as f64 * ratio).round() as u32).max(1);
        let ih = (new_h + 31) / 32 * 32;
        let iw = (new_w + 31) / 32 * 32;
        let resized =
            image::imageops::resize(rgb, new_w, new_h, image::imageops::FilterType::Triangle);
        let mut padded = RgbImage::from_pixel(iw, ih, image::Rgb([0, 0, 0]));
        image::imageops::overlay(&mut padded, &resized, 0, 0);

        let input = self.normalize_bgr(&padded, ih, iw);
        let output = Self::run_f32(&mut sessions.det, input)?;
        let shape = output.shape();
        if shape.len() < 2 {
            return Err(PageOcrError::Ocr(format!("det 输出维度异常:{shape:?}")));
        }
        let ph = shape[shape.len() - 2] as usize;
        let pw = shape[shape.len() - 1] as usize;
        if output.len() < ph * pw {
            return Err(PageOcrError::Ocr("det 输出尺寸不足".into()));
        }
        let data: Vec<f32> = output.iter().copied().collect();
        let prob_start = data.len() - ph * pw;
        let prob = &data[prob_start..];
        let prob_w = pw as u32;
        let prob_h = ph as u32;

        // 裁剪掉右侧/下侧 padding 后映射回原图坐标。
        let boxes = db_postprocess(
            prob,
            prob_w,
            prob_h,
            new_w,
            new_h,
            src_w,
            src_h,
            self.manifest.det_thresh,
            self.manifest.box_thresh,
            self.manifest.unclip_ratio,
            self.manifest.use_dilation,
        );
        Ok(boxes)
    }

    fn classify_crop(
        &self,
        crop: &RgbImage,
        sessions: &mut ModelSessions,
    ) -> Result<bool, PageOcrError> {
        let Some(cls) = sessions.cls.as_mut() else {
            return Ok(false);
        };
        let [ih, iw] = self.manifest.cls_input_size;
        let resized = image::imageops::resize(crop, iw, ih, image::imageops::FilterType::Triangle);
        let input = self.normalize_bgr(&resized, ih, iw);
        let output = Self::run_f32(cls, input)?;
        let shape = output.shape();
        if shape.len() < 2 || output.len() < 2 {
            return Err(PageOcrError::Ocr(format!("cls 输出维度异常:{shape:?}")));
        }
        let n = shape[shape.len() - 1] as usize;
        let data: Vec<f32> = output.iter().copied().collect();
        let start = data.len() - n;
        let (mut best, mut best_v) = (0usize, data[start]);
        for (i, &v) in data[start..].iter().enumerate() {
            if v > best_v {
                best = i;
                best_v = v;
            }
        }
        // RapidOCR/PaddleOCR 约定:label_list = ["0", "180"],score 超过阈值才旋转。
        Ok(best == 1 && best_v >= self.manifest.cls_thresh)
    }

    fn recognize_crop(
        &self,
        crop: &RgbImage,
        rotate180: bool,
        sessions: &mut ModelSessions,
    ) -> Result<String, PageOcrError> {
        let img = if rotate180 {
            DynamicImage::ImageRgb8(crop.clone()).rotate180().to_rgb8()
        } else {
            crop.clone()
        };
        // RapidOCR 风格:按宽高比计算宽度,不足 rec_input_size[1] 时补零到最小宽度;
        // 过宽的行保留真实宽度(上限 2048,与 Global.max_side_len 对齐)。
        let [ih, min_iw] = self.manifest.rec_input_size;
        let ratio = img.width() as f64 / img.height().max(1) as f64;
        let natural_w = ((ih as f64 * ratio).ceil() as u32).max(1);
        let batch_w = natural_w.max(min_iw).min(2048);
        let resized_w = natural_w.min(batch_w).max(1);
        let resized =
            image::imageops::resize(&img, resized_w, ih, image::imageops::FilterType::Triangle);
        let mut padded = RgbImage::from_pixel(batch_w, ih, image::Rgb([0, 0, 0]));
        image::imageops::overlay(&mut padded, &resized, 0, 0);
        let input = self.normalize_bgr(&padded, ih, batch_w);
        let output = Self::run_f32(&mut sessions.rec, input)?;
        let shape = output.shape();
        if shape.len() < 2 {
            return Err(PageOcrError::Ocr(format!("rec 输出维度异常:{shape:?}")));
        }
        let (t_len, c_len) = if shape.len() == 3 {
            (shape[1], shape[2])
        } else {
            (shape[0], shape[1])
        };
        let data: Vec<f32> = output.iter().copied().collect();
        let start = data.len() - t_len * c_len;
        Ok(ctc_decode(&data[start..], t_len, c_len, &self.chars))
    }
}

impl PageOcrBackend for PaddleOcrRecognizer {
    fn recognize_page_rgba(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<OcrLine>, PageOcrError> {
        let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
            .ok_or_else(|| PageOcrError::Decode("RGBA 尺寸与缓冲区不一致".into()))?;
        if width == 0 || height == 0 {
            return Err(PageOcrError::Decode("空图像".into()));
        }
        let rgb = DynamicImage::ImageRgba8(img).to_rgb8();
        let idx = self.next.fetch_add(1, Ordering::Relaxed) as usize % self.models.len();
        let mut guard = self
            .models
            .get(idx)
            .ok_or_else(|| PageOcrError::Ocr("会话池为空".into()))?
            .lock()
            .map_err(|_| PageOcrError::Ocr("会话池锁损坏".into()))?;
        let sessions = &mut *guard;
        let boxes = self.detect(&rgb, sessions)?;
        let mut lines = Vec::new();
        for b in boxes {
            let crop = crop_rotated(&rgb, &b);
            let rotate180 = self.classify_crop(&crop, sessions)?;
            let text = self.recognize_crop(&crop, rotate180, sessions)?;
            if text.trim().is_empty() {
                continue;
            }
            let (x0, y0, x1, y1) = b.normalized(width, height);
            lines.push(OcrLine {
                text: text.trim().to_string(),
                x0,
                y0,
                x1,
                y1,
            });
        }
        sort_lines(&mut lines);
        Ok(lines)
    }
}

// ── DB(可微分二值化)后处理 ──

struct DetBox {
    center: [f64; 2],
    w: f64,
    h: f64,
    angle: f64,
}

impl DetBox {
    fn normalized(&self, page_w: u32, page_h: u32) -> (f64, f64, f64, f64) {
        let (w, h) = (page_w.max(1) as f64, page_h.max(1) as f64);
        let (c, s) = (self.angle.cos(), self.angle.sin());
        let hw = self.w / 2.0;
        let hh = self.h / 2.0;
        let corners = [
            [
                self.center[0] - hw * c + hh * s,
                self.center[1] - hw * s - hh * c,
            ],
            [
                self.center[0] + hw * c + hh * s,
                self.center[1] + hw * s - hh * c,
            ],
            [
                self.center[0] + hw * c - hh * s,
                self.center[1] + hw * s + hh * c,
            ],
            [
                self.center[0] - hw * c - hh * s,
                self.center[1] - hw * s + hh * c,
            ],
        ];
        let x0 = corners.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let x1 = corners
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let y0 = corners.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let y1 = corners
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        (
            (x0 / w).clamp(0.0, 1.0),
            (y0 / h).clamp(0.0, 1.0),
            (x1 / w).clamp(0.0, 1.0),
            (y1 / h).clamp(0.0, 1.0),
        )
    }
}

/// DB 后处理:阈值化 → 连通域 → 最小外接矩形 → unclip → 分数过滤。
fn db_postprocess(
    prob: &[f32],
    prob_w: u32,
    _prob_h: u32,
    real_w: u32,
    real_h: u32,
    src_w: u32,
    _src_h: u32,
    thresh: f32,
    box_thresh: f32,
    unclip_ratio: f32,
    dilate: bool,
) -> Vec<DetBox> {
    let raw_mask: Vec<bool> = prob.iter().map(|&v| v >= thresh).collect();
    let mask: Vec<bool> = if dilate {
        // 2x2 全 1 膨胀,与 RapidOCR cv2.dilate(kernel=[[1,1],[1,1]]) 对齐。
        let mut m = raw_mask.clone();
        for y in 0.._prob_h {
            for x in 0..prob_w {
                let i = (y * prob_w + x) as usize;
                if raw_mask[i] {
                    for (dx, dy) in [(0u32, 0u32), (1, 0), (0, 1), (1, 1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < prob_w && ny < _prob_h {
                            m[(ny * prob_w + nx) as usize] = true;
                        }
                    }
                }
            }
        }
        m
    } else {
        raw_mask
    };
    let mut out = Vec::new();
    let mut seen = vec![false; mask.len()];
    let mut queue = std::collections::VecDeque::new();
    for y in 0..real_h {
        for x in 0..real_w {
            let idx = (y * prob_w + x) as usize;
            if seen[idx] || !mask[idx] {
                continue;
            }
            // BFS 连通域
            let mut comp = Vec::new();
            let mut score_sum = 0.0f64;
            queue.clear();
            queue.push_back((x, y));
            seen[idx] = true;
            while let Some((cx, cy)) = queue.pop_front() {
                comp.push([cx as f64, cy as f64]);
                score_sum += prob[(cy * prob_w + cx) as usize] as f64;
                for (dx, dy) in [(1i32, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= real_w as i32 || ny >= real_h as i32 {
                        continue;
                    }
                    let ni = (ny as u32 * prob_w + nx as u32) as usize;
                    if !seen[ni] && mask[ni] {
                        seen[ni] = true;
                        queue.push_back((nx as u32, ny as u32));
                    }
                }
            }
            if comp.len() < 16 {
                continue;
            }
            let (center, mut w, mut h, angle) = min_area_rect(&comp);
            let area = (w * h).max(1.0);
            let perimeter = 2.0 * (w + h).max(2.0);
            let d = unclip_ratio as f64 * area / perimeter;
            w += 2.0 * d;
            h += 2.0 * d;
            let score = score_sum / comp.len() as f64;
            if score < box_thresh as f64 {
                continue;
            }
            // 映射回原图坐标(左上原点)。
            let scale = src_w as f64 / real_w as f64;
            out.push(DetBox {
                center: [center[0] * scale, center[1] * scale],
                w: w * scale,
                h: h * scale,
                angle,
            });
        }
    }
    out
}

/// 凸包(Andrew 单调链)。
fn convex_hull(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    if pts.len() <= 2 {
        return pts;
    }
    pts.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal))
    });
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// 旋转卡壳求最小面积外接矩形;angle 为长轴方向(弧度)。
fn min_area_rect(pts: &[[f64; 2]]) -> ([f64; 2], f64, f64, f64) {
    let hull = convex_hull(pts.to_vec());
    if hull.len() <= 2 {
        let (mut x0, mut y0, mut x1, mut y1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for p in pts {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        return ([(x0 + x1) / 2.0, (y0 + y1) / 2.0], x1 - x0, y1 - y0, 0.0);
    }
    let n = hull.len();
    let mut best_area = f64::INFINITY;
    let mut best = ([0.0; 2], 0.0f64, 0.0f64, 0.0f64);
    for i in 0..n {
        let a = hull[i];
        let b = hull[(i + 1) % n];
        let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
        let (u, v) = (angle.cos(), angle.sin());
        let (mut min_u, mut max_u, mut min_v, mut max_v) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for p in &hull {
            let uu = p[0] * u + p[1] * v;
            let vv = -p[0] * v + p[1] * u;
            min_u = min_u.min(uu);
            max_u = max_u.max(uu);
            min_v = min_v.min(vv);
            max_v = max_v.max(vv);
        }
        let w = max_u - min_u;
        let h = max_v - min_v;
        let area = w * h;
        if area < best_area {
            best_area = area;
            let cu = (min_u + max_u) / 2.0;
            let cv = (min_v + max_v) / 2.0;
            let center = [cu * u - cv * v, cu * v + cv * u];
            let mut angle = angle;
            let (mut w, mut h) = (w, h);
            if w < h {
                std::mem::swap(&mut w, &mut h);
                angle += std::f64::consts::FRAC_PI_2;
            }
            best = (center, w, h, angle);
        }
    }
    best
}

/// 按矩形姿态从原图裁剪文本区域(双线性采样)。
fn crop_rotated(rgb: &RgbImage, b: &DetBox) -> RgbImage {
    let ow = b.w.ceil().max(2.0) as u32;
    let oh = b.h.ceil().max(2.0) as u32;
    let (c, s) = (b.angle.cos(), b.angle.sin());
    let mut out = RgbImage::new(ow, oh);
    for vy in 0..oh {
        for ux in 0..ow {
            let u = ux as f64 - (b.w / 2.0);
            let v = vy as f64 - (b.h / 2.0);
            let x = b.center[0] + u * c - v * s;
            let y = b.center[1] + u * s + v * c;
            let px = bilinear_sample(rgb, x, y);
            out.put_pixel(ux, vy, px);
        }
    }
    out
}

fn bilinear_sample(rgb: &RgbImage, x: f64, y: f64) -> image::Rgb<u8> {
    let (w, h) = (rgb.width() as f64, rgb.height() as f64);
    let x = x.clamp(0.0, w - 1.0);
    let y = y.clamp(0.0, h - 1.0);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(rgb.width() - 1);
    let y1 = (y0 + 1).min(rgb.height() - 1);
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let p00 = rgb.get_pixel(x0, y0).0;
    let p10 = rgb.get_pixel(x1, y0).0;
    let p01 = rgb.get_pixel(x0, y1).0;
    let p11 = rgb.get_pixel(x1, y1).0;
    let mut out = [0u8; 3];
    for c in 0..3 {
        let top = p00[c] as f64 * (1.0 - fx) + p10[c] as f64 * fx;
        let bottom = p01[c] as f64 * (1.0 - fx) + p11[c] as f64 * fx;
        out[c] = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
    }
    image::Rgb(out)
}

/// CTC 解码:blank=0,跳 blank、合并连续重复。
fn ctc_decode(data: &[f32], t_len: usize, c_len: usize, chars: &[String]) -> String {
    let mut out = String::new();
    let mut prev = 0usize;
    for t in 0..t_len {
        let base = t * c_len;
        let mut best = 0usize;
        let mut best_v = data[base];
        for c in 1..c_len {
            let v = data[base + c];
            if v > best_v {
                best = c;
                best_v = v;
            }
        }
        if best == 0 {
            prev = 0;
            continue;
        }
        if best != prev {
            if let Some(ch) = chars.get(best) {
                out.push_str(ch);
            }
        }
        prev = best;
    }
    out
}

/// 按阅读顺序排序:先按列(左→右),列内按行(上→下)。
/// 行聚类:垂直带重叠 >= 25% 并入同一视觉行(与 build_text_overlay 一致)。
pub fn sort_lines(lines: &mut [OcrLine]) {
    if lines.is_empty() {
        return;
    }
    let median_height = {
        let mut hs: Vec<f64> = lines.iter().map(|l| l.y1 - l.y0).collect();
        hs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        hs[hs.len() / 2]
    };
    let gap_threshold = (median_height * 0.75).max(0.008);

    let mut by_y: Vec<usize> = (0..lines.len()).collect();
    by_y.sort_by(|&a, &b| {
        lines[a]
            .y0
            .partial_cmp(&lines[b].y0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut visual: Vec<Vec<usize>> = Vec::new();
    for idx in by_y {
        let h = (lines[idx].y1 - lines[idx].y0).max(1e-6);
        if let Some(line) = visual.last_mut() {
            let &last = line.last().unwrap();
            let top = lines[idx].y0.max(lines[last].y0);
            let bottom = lines[idx].y1.min(lines[last].y1);
            if bottom - top >= 0.25 * h {
                line.push(idx);
                continue;
            }
        }
        visual.push(vec![idx]);
    }

    let mut cols: Vec<Vec<usize>> = Vec::new();
    let mut all: Vec<usize> = visual.iter().flatten().copied().collect();
    all.sort_by(|&a, &b| {
        lines[a]
            .x0
            .partial_cmp(&lines[b].x0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for idx in all {
        let left = lines[idx].x0;
        if let Some(&last) = cols.last().and_then(|c| c.last()) {
            if left - lines[last].x0 > gap_threshold {
                cols.push(Vec::new());
            }
        } else {
            cols.push(Vec::new());
        }
        cols.last_mut().unwrap().push(idx);
    }
    let mut order = Vec::new();
    for col in &mut cols {
        col.sort_by(|&a, &b| {
            lines[a]
                .y0
                .partial_cmp(&lines[b].y0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        order.extend(col.iter().copied());
    }
    let sorted = order;
    let snapshot: Vec<OcrLine> = sorted.iter().map(|&i| lines[i].clone()).collect();
    for (dst, src) in lines.iter_mut().zip(snapshot) {
        *dst = src;
    }
}

/// 归一化坐标（0..1，原点左上）的单字符盒。页面 OCR 只有行级框，
/// 这里把一行按字符数均分，让阅读器可以按字符选中。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedChar {
    pub ch: char,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub fn normalized_chars(lines: &[OcrLine]) -> Vec<NormalizedChar> {
    let mut out = Vec::new();
    for line in lines {
        let chars: Vec<char> = line.text.chars().filter(|c| !c.is_control()).collect();
        if chars.is_empty() {
            continue;
        }
        let width = (line.x1 - line.x0).max(0.001);
        let cw = width / chars.len() as f64;
        let height = (line.y1 - line.y0).max(0.001);
        for (index, ch) in chars.into_iter().enumerate() {
            out.push(NormalizedChar {
                ch,
                x: line.x0 + cw * index as f64,
                y: line.y0,
                w: cw,
                h: height,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_chars_are_distributed_across_the_box() {
        let line = OcrLine {
            text: "ab".into(),
            x0: 0.1,
            y0: 0.2,
            x1: 0.5,
            y1: 0.3,
        };
        let chars = normalized_chars(&[line]);
        assert_eq!(chars.len(), 2);
        assert!((chars[0].x - 0.1).abs() < 1e-9);
        assert!((chars[1].x - 0.3).abs() < 1e-9);
        assert!((chars[0].w - 0.2).abs() < 1e-9);
    }
}
