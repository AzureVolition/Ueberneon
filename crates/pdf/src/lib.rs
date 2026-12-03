// ── 自研 PDFium FFI 封装层 ──
//
// 不依赖 pdfium-render(未到 1.0),只封装阅读器与文本提取需要的 API 子集:
//   FPDF_InitLibrary / FPDF_LoadDocument / FPDF_GetPageCount
//   FPDF_GetPageWidth / FPDF_GetPageHeight / FPDF_LoadPage / FPDF_ClosePage
//   FPDFBitmap_CreateEx / FPDFBitmap_Destroy / FPDF_RenderPageBitmap
//   FPDF_CloseDocument / FPDFText_LoadPage / FPDFText_CountChars
//   FPDFText_GetUnicode / FPDFText_ClosePage
//
// PDFium 动态库在构建期由 build.rs 嵌入可执行文件,运行时首次解压到
// ~/Library/Caches/ueberneon/pdfium-7961/ 后经 libloading 加载;
// 也可用 PDFIUM_LIB_PATH 环境变量直接指定 dylib 路径。
//
// PDFium 不是线程安全的,所有调用通过全局 Mutex 串行化。

use std::env;
use std::ffi::CString;
use std::fmt;
use std::fs;
use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use libloading::{Library, Symbol};

pub mod layout;
mod paths;

const PDFIUM_VERSION: &str = "7961";
#[cfg_attr(not(ueberneon_pdfium_embedded), allow(dead_code))]
const MIN_LIB_BYTES: u64 = 1_000_000;

/// 构建期由 build.rs 放到 OUT_DIR 的 PDFium 动态库字节。
///
/// 只有 build.rs 真的内嵌了才有(`ueberneon_pdfium_embedded`)。其它 target
/// 上编译照常通过,运行时必须用 `PDFIUM_LIB_PATH` 指定动态库。
#[cfg(ueberneon_pdfium_embedded)]
const EMBEDDED_PDFIUM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libpdfium.dylib"));

// ── 不透明句柄 ──

#[allow(non_camel_case_types)]
type FPDF_DOCUMENT = *mut c_void;
#[allow(non_camel_case_types)]
type FPDF_PAGE = *mut c_void;
#[allow(non_camel_case_types)]
type FPDF_BITMAP = *mut c_void;
#[allow(non_camel_case_types)]
type FPDF_TEXTPAGE = *mut c_void;
#[allow(non_camel_case_types)]
type FPDF_BOOKMARK = *mut c_void;
#[allow(non_camel_case_types)]
type FPDF_DEST = *mut c_void;

/// FPDFBitmap_BGRx:4 字节/像素,无 alpha。
/// 注意:PDFium chromium/7961 起该值从 0 改为 3(0 = FPDFBitmap_Unknown)。
const FPDF_BITMAP_BGRX: c_int = 3;

// ── 错误类型 ──

#[derive(Debug)]
pub enum PdfiumError {
    /// 动态库加载/初始化失败
    Init(String),
    /// 文档打开失败
    Load { path: PathBuf, reason: String },
    /// 页面渲染失败
    Render(String),
    /// 文本提取失败
    Text(String),
    /// 文件系统错误
    Io(std::io::Error),
}

impl fmt::Display for PdfiumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PdfiumError::Init(msg) => write!(f, "PDFium 初始化失败:{msg}"),
            PdfiumError::Load { path, reason } => {
                write!(f, "打开 PDF 失败 {}:{reason}", path.display())
            }
            PdfiumError::Render(msg) => write!(f, "PDF 渲染失败:{msg}"),
            PdfiumError::Text(msg) => write!(f, "PDF 文本提取失败:{msg}"),
            PdfiumError::Io(e) => write!(f, "PDFium 文件操作失败:{e}"),
        }
    }
}

impl std::error::Error for PdfiumError {}

/// 单个文本字符及其在 PDF 用户空间(点)中的包围盒。
/// 坐标原点在页面左下角,y 向上。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    pub ch: char,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
    /// PDFium 报告的字号(点)。用于区分“小字层”(真实小字号)与
    /// 全小写正文行(字形包围盒偏矮但字号相同)。
    pub font_size: f64,
}

/// 一个字符的字符盒(PDF 用户空间坐标,原点左下)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharRect {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
    pub font_size: f64,
}

/// 一个字符，连同它在页面正文里的位置。
///
/// `index` 是这个字符在 [`PdfDocument::page_text`] 返回的字符串里的字符下标（0 起）。
/// 正文与字符盒从同一次遍历出来，所以这个下标不可能对不上——引用映射靠的就是它
/// （见 `docs/decisions/0006`）。
///
/// `rect` 为 `None` 表示 PDFium 拿不到这一格的字符盒（旋转文字、被裁掉的字形等）：
/// 它照样在正文里，只是不能被高亮。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageChar {
    pub ch: char,
    pub index: u32,
    pub rect: Option<CharRect>,
}

/// PDF 书签条目（目录树节点）。
#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub title: String,
    /// 0-based 页面索引（无目标页时为 None）。
    pub page_index: Option<u32>,
    /// 树深度，根为 0。
    pub level: u32,
}

// ── 函数指针类型 ──

type FnInitLibrary = unsafe extern "C" fn();
type FnLoadDocument = unsafe extern "C" fn(*const c_char, *const c_char) -> FPDF_DOCUMENT;
type FnGetPageCount = unsafe extern "C" fn(FPDF_DOCUMENT) -> c_int;
type FnGetPageWidth = unsafe extern "C" fn(FPDF_PAGE) -> f64;
type FnGetPageHeight = unsafe extern "C" fn(FPDF_PAGE) -> f64;
type FnLoadPage = unsafe extern "C" fn(FPDF_DOCUMENT, c_int) -> FPDF_PAGE;
type FnClosePage = unsafe extern "C" fn(FPDF_PAGE);
type FnBitmapCreateEx =
    unsafe extern "C" fn(c_int, c_int, c_int, *mut c_void, c_int) -> FPDF_BITMAP;
type FnRenderPageBitmap =
    unsafe extern "C" fn(FPDF_BITMAP, FPDF_PAGE, c_int, c_int, c_int, c_int, c_int, c_int);
type FnBitmapDestroy = unsafe extern "C" fn(FPDF_BITMAP);
type FnCloseDocument = unsafe extern "C" fn(FPDF_DOCUMENT);
type FnTextLoadPage = unsafe extern "C" fn(FPDF_PAGE) -> FPDF_TEXTPAGE;
type FnTextCountChars = unsafe extern "C" fn(FPDF_TEXTPAGE) -> c_int;
type FnTextGetUnicode = unsafe extern "C" fn(FPDF_TEXTPAGE, c_int) -> c_uint;
type FnTextGetCharBox =
    unsafe extern "C" fn(FPDF_TEXTPAGE, c_int, *mut f64, *mut f64, *mut f64, *mut f64) -> c_int;
type FnTextGetFontSize = unsafe extern "C" fn(FPDF_TEXTPAGE, c_int) -> f64;
type FnTextClosePage = unsafe extern "C" fn(FPDF_TEXTPAGE);
type FnBookmarkGetFirstChild = unsafe extern "C" fn(FPDF_DOCUMENT, FPDF_BOOKMARK) -> FPDF_BOOKMARK;
type FnBookmarkGetNextSibling = unsafe extern "C" fn(FPDF_DOCUMENT, FPDF_BOOKMARK) -> FPDF_BOOKMARK;
type FnBookmarkGetTitle = unsafe extern "C" fn(FPDF_BOOKMARK, *mut u8, c_ulong) -> c_ulong;
type FnBookmarkGetDest = unsafe extern "C" fn(FPDF_DOCUMENT, FPDF_BOOKMARK) -> FPDF_DEST;
type FnDestGetDestPageIndex = unsafe extern "C" fn(FPDF_DOCUMENT, FPDF_DEST) -> c_int;

#[derive(Clone, Copy)]
struct Bindings {
    init_library: FnInitLibrary,
    load_document: FnLoadDocument,
    get_page_count: FnGetPageCount,
    get_page_width: FnGetPageWidth,
    get_page_height: FnGetPageHeight,
    load_page: FnLoadPage,
    close_page: FnClosePage,
    bitmap_create_ex: FnBitmapCreateEx,
    render_page_bitmap: FnRenderPageBitmap,
    bitmap_destroy: FnBitmapDestroy,
    close_document: FnCloseDocument,
    text_load_page: FnTextLoadPage,
    text_count_chars: FnTextCountChars,
    text_get_unicode: FnTextGetUnicode,
    text_get_char_box: FnTextGetCharBox,
    text_get_font_size: FnTextGetFontSize,
    text_close_page: FnTextClosePage,
    bookmark_get_first_child: FnBookmarkGetFirstChild,
    bookmark_get_next_sibling: FnBookmarkGetNextSibling,
    bookmark_get_title: FnBookmarkGetTitle,
    bookmark_get_dest: FnBookmarkGetDest,
    dest_get_dest_page_index: FnDestGetDestPageIndex,
}

// ── Pdfium 实例 ──

pub struct Pdfium {
    /// 保持动态库句柄存活(字段顺序:library 先于 bindings,析构时 library 最后释放)
    _library: Library,
    bindings: Bindings,
}

impl Pdfium {
    /// 从嵌入字节(或 PDFIUM_LIB_PATH)加载 PDFium 并初始化。
    pub(crate) fn load() -> Result<Self, PdfiumError> {
        let path = resolve_library_path()?;
        Self::load_from_path_impl(&path)
    }

    /// 从显式路径加载(测试与 PDFIUM_LIB_PATH 使用)。
    #[cfg(test)]
    pub fn load_from_path(path: &Path) -> Result<Self, PdfiumError> {
        Self::load_from_path_impl(path)
    }

    fn load_from_path_impl(path: &Path) -> Result<Self, PdfiumError> {
        // libloading 的 Library::new 在 macOS 上等价于 dlopen,成功后库句柄保持存活。
        let library = unsafe { Library::new(path) }.map_err(|e| {
            PdfiumError::Init(format!("无法加载 PDFium 动态库 {}:{e}", path.display()))
        })?;

        let bindings = unsafe {
            Bindings {
                init_library: binding(&library, b"FPDF_InitLibrary\0").map_err(bind_err)?,
                load_document: binding(&library, b"FPDF_LoadDocument\0").map_err(bind_err)?,
                get_page_count: binding(&library, b"FPDF_GetPageCount\0").map_err(bind_err)?,
                get_page_width: binding(&library, b"FPDF_GetPageWidth\0").map_err(bind_err)?,
                get_page_height: binding(&library, b"FPDF_GetPageHeight\0").map_err(bind_err)?,
                load_page: binding(&library, b"FPDF_LoadPage\0").map_err(bind_err)?,
                close_page: binding(&library, b"FPDF_ClosePage\0").map_err(bind_err)?,
                bitmap_create_ex: binding(&library, b"FPDFBitmap_CreateEx\0").map_err(bind_err)?,
                render_page_bitmap: binding(&library, b"FPDF_RenderPageBitmap\0")
                    .map_err(bind_err)?,
                bitmap_destroy: binding(&library, b"FPDFBitmap_Destroy\0").map_err(bind_err)?,
                close_document: binding(&library, b"FPDF_CloseDocument\0").map_err(bind_err)?,
                text_load_page: binding(&library, b"FPDFText_LoadPage\0").map_err(bind_err)?,
                text_count_chars: binding(&library, b"FPDFText_CountChars\0").map_err(bind_err)?,
                text_get_unicode: binding(&library, b"FPDFText_GetUnicode\0").map_err(bind_err)?,
                text_get_char_box: binding(&library, b"FPDFText_GetCharBox\0").map_err(bind_err)?,
                text_get_font_size: binding(&library, b"FPDFText_GetFontSize\0")
                    .map_err(bind_err)?,
                text_close_page: binding(&library, b"FPDFText_ClosePage\0").map_err(bind_err)?,
                bookmark_get_first_child: binding(&library, b"FPDFBookmark_GetFirstChild\0")
                    .map_err(bind_err)?,
                bookmark_get_next_sibling: binding(&library, b"FPDFBookmark_GetNextSibling\0")
                    .map_err(bind_err)?,
                bookmark_get_title: binding(&library, b"FPDFBookmark_GetTitle\0")
                    .map_err(bind_err)?,
                bookmark_get_dest: binding(&library, b"FPDFBookmark_GetDest\0")
                    .map_err(bind_err)?,
                dest_get_dest_page_index: binding(&library, b"FPDFDest_GetDestPageIndex\0")
                    .map_err(bind_err)?,
            }
        };

        unsafe {
            (bindings.init_library)();
        }

        Ok(Self {
            _library: library,
            bindings,
        })
    }

    // ── 内部操作(调用方已持有全局 Mutex) ──

    fn open_document(&self, path: &Path) -> Result<PdfDocument, PdfiumError> {
        let cpath =
            CString::new(path.to_string_lossy().as_bytes()).map_err(|_| PdfiumError::Load {
                path: path.to_path_buf(),
                reason: "路径包含 NUL 字节".into(),
            })?;
        unsafe {
            let handle = (self.bindings.load_document)(cpath.as_ptr(), std::ptr::null());
            if handle.is_null() {
                return Err(PdfiumError::Load {
                    path: path.to_path_buf(),
                    reason: "FPDF_LoadDocument 返回空句柄(文件损坏、密码保护或路径不支持)".into(),
                });
            }
            let count = (self.bindings.get_page_count)(handle);
            if count <= 0 {
                (self.bindings.close_document)(handle);
                return Err(PdfiumError::Load {
                    path: path.to_path_buf(),
                    reason: "PDF 没有可读取的页面".into(),
                });
            }
            Ok(PdfDocument {
                handle,
                page_count: count as u32,
            })
        }
    }

    /// 一次遍历：每个字符连同它在正文里的下标与字符盒。
    ///
    /// 正文与字形必须共用这一次遍历。分成两次遍历，就等于允许两份结果各自漏字，
    /// 而后面的引用映射要在这两份之间换算下标——那是引用失败的老根（见
    /// `docs/decisions/0006`）。
    fn page_chars(
        &self,
        doc: FPDF_DOCUMENT,
        page_index: u32,
    ) -> Result<Vec<PageChar>, PdfiumError> {
        unsafe {
            let page = (self.bindings.load_page)(doc, page_index as c_int);
            if page.is_null() {
                return Err(PdfiumError::Text(format!(
                    "FPDF_LoadPage({page_index}) 返回空句柄"
                )));
            }
            let text_page = (self.bindings.text_load_page)(page);
            if text_page.is_null() {
                (self.bindings.close_page)(page);
                return Err(PdfiumError::Text(format!(
                    "FPDFText_LoadPage({page_index}) 返回空句柄"
                )));
            }

            let count = (self.bindings.text_count_chars)(text_page);
            let mut out = Vec::with_capacity(count.max(0) as usize);
            let mut index: u32 = 0;
            for i in 0..count {
                let cp = (self.bindings.text_get_unicode)(text_page, i);
                let Some(ch) = char::from_u32(cp) else {
                    continue;
                };
                let mut left = 0.0;
                let mut right = 0.0;
                let mut bottom = 0.0;
                let mut top = 0.0;
                let ok = (self.bindings.text_get_char_box)(
                    text_page,
                    i,
                    &mut left,
                    &mut right,
                    &mut bottom,
                    &mut top,
                );
                let rect = (ok != 0).then(|| CharRect {
                    left,
                    bottom,
                    right,
                    top,
                    font_size: (self.bindings.text_get_font_size)(text_page, i),
                });
                out.push(PageChar { ch, index, rect });
                index += 1;
            }

            (self.bindings.text_close_page)(text_page);
            (self.bindings.close_page)(page);
            Ok(out)
        }
    }

    fn page_text(&self, doc: FPDF_DOCUMENT, page_index: u32) -> Result<String, PdfiumError> {
        let chars = self.page_chars(doc, page_index)?;
        Ok(chars.into_iter().map(|c| c.ch).collect())
    }

    fn page_text_chars(
        &self,
        doc: FPDF_DOCUMENT,
        page_index: u32,
    ) -> Result<Vec<TextChar>, PdfiumError> {
        let chars = self.page_chars(doc, page_index)?;
        Ok(chars
            .into_iter()
            .filter(|c| c.ch != '\0')
            .filter_map(|c| {
                let rect = c.rect?;
                Some(TextChar {
                    ch: c.ch,
                    left: rect.left,
                    bottom: rect.bottom,
                    right: rect.right,
                    top: rect.top,
                    font_size: rect.font_size,
                })
            })
            .collect())
    }

    fn bookmarks(&self, doc: FPDF_DOCUMENT) -> Result<Vec<Bookmark>, PdfiumError> {
        let mut out = Vec::new();
        unsafe {
            let root = (self.bindings.bookmark_get_first_child)(doc, std::ptr::null_mut());
            self.collect_bookmarks(doc, root, 0, &mut out);
        }
        Ok(out)
    }

    fn collect_bookmarks(
        &self,
        doc: FPDF_DOCUMENT,
        mut bm: FPDF_BOOKMARK,
        level: u32,
        out: &mut Vec<Bookmark>,
    ) {
        while !bm.is_null() {
            let (title, page_index) = unsafe {
                let title = self.bookmark_title(bm);
                let dest = (self.bindings.bookmark_get_dest)(doc, bm);
                let page_index = if dest.is_null() {
                    None
                } else {
                    let idx = (self.bindings.dest_get_dest_page_index)(doc, dest);
                    if idx < 0 { None } else { Some(idx as u32) }
                };
                (title, page_index)
            };
            out.push(Bookmark {
                title,
                page_index,
                level,
            });
            let child = unsafe { (self.bindings.bookmark_get_first_child)(doc, bm) };
            if !child.is_null() {
                self.collect_bookmarks(doc, child, level + 1, out);
            }
            bm = unsafe { (self.bindings.bookmark_get_next_sibling)(doc, bm) };
        }
    }

    /// FPDFBookmark_GetTitle 返回 UTF-16LE 字节（含可能的结尾 NUL）。
    fn bookmark_title(&self, bm: FPDF_BOOKMARK) -> String {
        let needed = unsafe { (self.bindings.bookmark_get_title)(bm, std::ptr::null_mut(), 0) };
        if needed == 0 {
            return String::new();
        }
        let mut buf = vec![0u8; (needed as usize).saturating_add(2)];
        let written = unsafe {
            (self.bindings.bookmark_get_title)(bm, buf.as_mut_ptr(), buf.len() as c_ulong)
        };
        let len = (written as usize).min(buf.len());
        let units: Vec<u16> = buf[..len]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    }

    fn page_size(&self, doc: FPDF_DOCUMENT, page_index: u32) -> Result<(f32, f32), PdfiumError> {
        unsafe {
            let page = (self.bindings.load_page)(doc, page_index as c_int);
            if page.is_null() {
                return Err(PdfiumError::Render(format!(
                    "FPDF_LoadPage({page_index}) 返回空句柄"
                )));
            }
            let w = (self.bindings.get_page_width)(page) as f32;
            let h = (self.bindings.get_page_height)(page) as f32;
            (self.bindings.close_page)(page);
            Ok((w, h))
        }
    }

    /// 光栅化一页到裸像素缓冲（PDFium 的 BGRx 布局：4 字节/像素，byte order 蓝绿红 + 未用字节）。
    ///
    /// 两条出图路径（PNG / BGRA）共用它：`render_page_png` 只是在这里多走一步
    /// BGRx→RGB 与 PNG 编码，像素本身必须同源，否则「省时间」会悄悄把画面改掉。
    fn rasterize(
        &self,
        doc: FPDF_DOCUMENT,
        page_index: u32,
        scale: f32,
    ) -> Result<(u32, u32, Vec<u8>), PdfiumError> {
        // `max(…).min(…)` rather than `clamp`: `f32::clamp` returns NaN for a
        // NaN input, and a NaN scale would propagate into the bitmap dimensions.
        #[allow(clippy::manual_clamp)]
        let scale = scale.max(0.25).min(8.0);
        let (width_pt, height_pt) = self.page_size(doc, page_index)?;
        let width = ((width_pt as f64 * scale as f64).round().max(1.0)) as c_int;
        let height = ((height_pt as f64 * scale as f64).round().max(1.0)) as c_int;

        unsafe {
            let page = (self.bindings.load_page)(doc, page_index as c_int);
            if page.is_null() {
                return Err(PdfiumError::Render(format!(
                    "FPDF_LoadPage({page_index}) 返回空句柄"
                )));
            }

            // PDFium 不会主动清空背景,先填白色,否则透明背景会变成黑底。
            // 顺带把 alpha 字节定成 255：BGRx 的第 4 字节 PDFium 从不写
            // (`FPDFBitmap_BGRx`: "4 bytes per pixel, byte order: blue, green, red, unused"),
            // 而 PNG 路径解出来的 alpha 恒为 255——两条路径要逐字节一致就得靠这个预填。
            let mut buffer = vec![255u8; (width as usize) * (height as usize) * 4];
            let bitmap = (self.bindings.bitmap_create_ex)(
                width,
                height,
                FPDF_BITMAP_BGRX,
                buffer.as_mut_ptr() as *mut c_void,
                width * 4,
            );
            if bitmap.is_null() {
                (self.bindings.close_page)(page);
                return Err(PdfiumError::Render(format!(
                    "FPDFBitmap_CreateEx({width}x{height}) 返回空句柄"
                )));
            }

            (self.bindings.render_page_bitmap)(
                bitmap, page, 0, 0, width, height, 0, /* rotate */
                0, /* flags */
            );
            (self.bindings.bitmap_destroy)(bitmap);
            (self.bindings.close_page)(page);
            Ok((width as u32, height as u32, buffer))
        }
    }

    fn render_page_png(
        &self,
        doc: FPDF_DOCUMENT,
        page_index: u32,
        scale: f32,
    ) -> Result<Vec<u8>, PdfiumError> {
        let (width, height, bgra) = self.rasterize(doc, page_index, scale)?;
        // BGRx → RGB(去掉未用的 X 通道,PNG 更小、编码更快)
        let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
        for px in bgra.as_chunks::<4>().0 {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        encode_png(width, height, rgb)
    }

    fn close_document(&self, doc: FPDF_DOCUMENT) {
        unsafe {
            (self.bindings.close_document)(doc);
        }
    }
}

unsafe fn binding<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, libloading::Error> {
    let symbol: Symbol<T> = unsafe { lib.get(name)? };
    Ok(*symbol)
}

fn bind_err(e: libloading::Error) -> PdfiumError {
    PdfiumError::Init(format!("加载 PDFium 函数符号失败:{e}"))
}

// ── 全局单例与安全入口 ──

static PDFIUM: OnceLock<Mutex<Pdfium>> = OnceLock::new();

fn with_pdfium<T>(f: impl FnOnce(&Pdfium) -> Result<T, PdfiumError>) -> Result<T, PdfiumError> {
    let pdfium = match PDFIUM.get() {
        Some(p) => p,
        None => {
            // 初始化必须串行：FPDF_InitLibrary 不是线程安全的，
            // 并发首次调用（例如多个测试/多个渲染任务同时 open）会导致崩溃。
            let _init_guard = PDFIUM_INIT
                .lock()
                .map_err(|_| PdfiumError::Init("pdfium init mutex poisoned".into()))?;
            match PDFIUM.get() {
                Some(p) => p,
                None => {
                    let init = Mutex::new(Pdfium::load()?);
                    let _ = PDFIUM.set(init);
                    PDFIUM.get().expect("PDFIUM OnceLock 刚写入,必然可取到")
                }
            }
        }
    };
    let guard = pdfium
        .lock()
        .map_err(|_| PdfiumError::Init("pdfium mutex poisoned".into()))?;
    f(&guard)
}

/// 串行化 PDFium 首次初始化（FPDF_InitLibrary 非线程安全）。
static PDFIUM_INIT: Mutex<()> = Mutex::new(());

/// 打开 PDF 文件,返回文档句柄(所有页面操作都会串行访问 PDFium)。
pub fn open(path: &Path) -> Result<PdfDocument, PdfiumError> {
    with_pdfium(|pdf| pdf.open_document(path))
}

/// 已打开的 PDF 文档。句柄通过全局 Mutex 串行访问,可跨线程 Send。
#[derive(Debug)]
pub struct PdfDocument {
    handle: FPDF_DOCUMENT,
    page_count: u32,
}

// 所有 PDFium 调用都经过全局 Mutex,原始句柄仅在文档存活期间使用,
// 因此可以安全地在线程间移动。
unsafe impl Send for PdfDocument {}
unsafe impl Sync for PdfDocument {}

impl PdfDocument {
    pub fn page_count(&self) -> u32 {
        self.page_count
    }

    /// 提取第 page_index 页(0-based)的文本。
    pub fn page_text(&self, page_index: u32) -> Result<String, PdfiumError> {
        if page_index >= self.page_count {
            return Err(PdfiumError::Text(format!(
                "page {page_index} out of range (count={})",
                self.page_count
            )));
        }
        with_pdfium(|pdf| pdf.page_text(self.handle, page_index))
    }

    /// 提取第 page_index 页(0-based)的字符及包围盒(PDF 用户空间坐标,原点左下)。
    pub fn page_text_chars(&self, page_index: u32) -> Result<Vec<TextChar>, PdfiumError> {
        if page_index >= self.page_count {
            return Err(PdfiumError::Text(format!(
                "page {page_index} out of range (count={})",
                self.page_count
            )));
        }
        with_pdfium(|pdf| pdf.page_text_chars(self.handle, page_index))
    }

    /// 一次遍历拿到「每个字符 + 它在正文里的下标 + 字符盒」。
    ///
    /// `page_text` 与 `page_text_chars` 都是它的视图，所以两者不可能各自漏字。
    pub fn page_chars(&self, page_index: u32) -> Result<Vec<PageChar>, PdfiumError> {
        if page_index >= self.page_count {
            return Err(PdfiumError::Text(format!(
                "page {page_index} out of range (count={})",
                self.page_count
            )));
        }
        with_pdfium(|pdf| pdf.page_chars(self.handle, page_index))
    }

    /// 读取 PDF 书签树（目录），按文档顺序深度优先展开。
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>, PdfiumError> {
        with_pdfium(|pdf| pdf.bookmarks(self.handle))
    }

    /// 以 scale(像素/点,1.0 = 72dpi)渲染第 page_index 页为 PNG 字节。
    pub fn render_page_png(&self, page_index: u32, scale: f32) -> Result<Vec<u8>, PdfiumError> {
        if page_index >= self.page_count {
            return Err(PdfiumError::Render(format!(
                "page {page_index} out of range (count={})",
                self.page_count
            )));
        }
        with_pdfium(|pdf| pdf.render_page_png(self.handle, page_index, scale))
    }

    /// 以 scale(像素/点,1.0 = 72dpi)渲染第 page_index 页为裸 **BGRA** 像素。
    ///
    /// 与 [`Self::render_page_png`] 同一段光栅化，只省掉 BGRx→RGB 与 PNG 编码
    /// （每页 11–27ms）。返回 `(宽, 高, 像素)`，像素布局是 4 字节/像素、
    /// byte order 蓝绿红 + alpha 恒 255——正好是 GPUI `RenderImage` 内部要的布局，
    /// 所以交图不用再换通道。
    #[allow(clippy::type_complexity)]
    pub fn render_page_bgra(
        &self,
        page_index: u32,
        scale: f32,
    ) -> Result<(u32, u32, Vec<u8>), PdfiumError> {
        if page_index >= self.page_count {
            return Err(PdfiumError::Render(format!(
                "page {page_index} out of range (count={})",
                self.page_count
            )));
        }
        with_pdfium(|pdf| pdf.rasterize(self.handle, page_index, scale))
    }

    /// 第 page_index 页(0-based)的尺寸(点)。
    pub fn page_size(&self, page_index: u32) -> Result<(f32, f32), PdfiumError> {
        if page_index >= self.page_count {
            return Err(PdfiumError::Render(format!(
                "page {page_index} out of range (count={})",
                self.page_count
            )));
        }
        with_pdfium(|pdf| pdf.page_size(self.handle, page_index))
    }
}

impl Drop for PdfDocument {
    fn drop(&mut self) {
        let handle = self.handle;
        let _ = with_pdfium(|pdf| {
            pdf.close_document(handle);
            Ok(())
        });
    }
}

// ── 库路径解析与解压 ──

fn resolve_library_path() -> Result<PathBuf, PdfiumError> {
    if let Ok(override_path) = env::var("PDFIUM_LIB_PATH") {
        let path = PathBuf::from(&override_path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(PdfiumError::Init(format!(
            "PDFIUM_LIB_PATH 指向的文件不存在:{}",
            path.display()
        )));
    }

    #[cfg(ueberneon_pdfium_embedded)]
    {
        let cache_dir = library_cache_dir();
        let dest = cache_dir.join("libpdfium.dylib");
        if is_plausible(&dest) {
            return Ok(dest);
        }

        fs::create_dir_all(&cache_dir).map_err(PdfiumError::Io)?;
        let tmp = cache_dir.join(format!(
            ".libpdfium.{}.{:?}.tmp",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::write(&tmp, EMBEDDED_PDFIUM).map_err(PdfiumError::Io)?;
        fs::rename(&tmp, &dest).map_err(PdfiumError::Io)?;

        if is_plausible(&dest) {
            Ok(dest)
        } else {
            Err(PdfiumError::Init("嵌入的 PDFium 动态库解压后异常".into()))
        }
    }

    #[cfg(not(ueberneon_pdfium_embedded))]
    {
        Err(PdfiumError::Init(
            "这次构建没有内嵌 PDFium(仅 macOS arm64 自动内嵌)。\
             请用 PDFIUM_LIB_PATH 指向 libpdfium 动态库后重启。"
                .to_string(),
        ))
    }
}

/// 动态库缓存目录：测试构建用系统临时目录，避免依赖 ~/Library/Caches。
#[cfg_attr(not(ueberneon_pdfium_embedded), allow(dead_code))]
fn library_cache_dir() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join(format!(
            "ueberneon-pdfium-{PDFIUM_VERSION}-{}",
            std::process::id()
        ))
    } else {
        paths::home_dir()
            .join("Library/Caches/ueberneon")
            .join(format!("pdfium-{PDFIUM_VERSION}"))
    }
}

#[cfg_attr(not(ueberneon_pdfium_embedded), allow(dead_code))]
fn is_plausible(path: &Path) -> bool {
    path.is_file()
        && path
            .metadata()
            .map(|m| m.len() > MIN_LIB_BYTES)
            .unwrap_or(false)
}

fn encode_png(width: u32, height: u32, rgb: Vec<u8>) -> Result<Vec<u8>, PdfiumError> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{DynamicImage, RgbImage};

    let img = RgbImage::from_raw(width, height, rgb)
        .ok_or_else(|| PdfiumError::Render("PNG 像素缓冲区尺寸不匹配".into()))?;
    let mut out = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive);
    DynamicImage::ImageRgb8(img)
        .write_with_encoder(encoder)
        .map_err(|e| PdfiumError::Render(format!("PNG 编码失败:{e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures")).join(name)
    }

    /// 裸 BGRA 与 PNG 必须逐字节同像素。
    ///
    /// 这条守的是「省时间但不能画错」：省掉的正是 BGRx→RGB 那一步，
    /// 一旦换通道的顺序写反（红蓝互换），肉眼在小图上不明显，测试要立刻红。
    /// 同时钉住 alpha 恒 255——PDFium 的 BGRx 不写第 4 字节，靠缓冲区预填白色到位。
    #[test]
    fn bgra_matches_png_pixels() {
        // 必须用**有颜色**的样张：白底黑字上红绿蓝恒相等，把通道顺序写反也全绿，
        // 这条断言就成了恒真。样张由 `tests/fixtures/make_color_pdf.py` 生成。
        let doc = open(&fixture("sample-color.pdf")).expect("打开样张");
        assert!(doc.page_count() >= 1);

        for scale in [1.0f32, 1.5] {
            let (width, height, bgra) = doc.render_page_bgra(0, scale).expect("渲染 BGRA");
            let png = doc.render_page_png(0, scale).expect("渲染 PNG");
            let rgb = image::load_from_memory(&png).expect("解 PNG").to_rgb8();

            assert_eq!(
                (rgb.width(), rgb.height()),
                (width, height),
                "两条路径的尺寸必须一致（scale={scale}）"
            );
            assert_eq!(bgra.len(), width as usize * height as usize * 4);

            // 样张自带的「牙齿」：纯红/纯绿/纯蓝各至少出现一个像素。
            // 少了它，通道顺序的错误在这条测试里看不出来。
            for (name, want) in [
                ("纯红 r=255,b=0", [255u8, 0, 0]),
                ("纯绿 g=255", [0, 255, 0]),
                ("纯蓝 b=255,r=0", [0, 0, 255]),
            ] {
                assert!(
                    rgb.pixels().any(|p| p.0 == want),
                    "样张里没有{name}像素：这条断言对通道互换不敏感（scale={scale}）"
                );
            }

            let mut bad = 0usize;
            let mut first: Option<(usize, [u8; 4], [u8; 3])> = None;
            for (i, px) in bgra.as_chunks::<4>().0.iter().enumerate() {
                let got = [px[0], px[1], px[2], px[3]];
                let (x, y) = (i as u32 % width, i as u32 / width);
                let want = rgb.get_pixel(x, y).0;
                // BGRA 的蓝绿红 == RGB 的红绿蓝反过来；alpha 恒 255。
                if got[0] != want[2] || got[1] != want[1] || got[2] != want[0] || got[3] != 255 {
                    bad += 1;
                    if first.is_none() {
                        first = Some((i, got, want));
                    }
                }
            }
            assert_eq!(
                bad, 0,
                "scale={scale}：{bad} 个像素与 PNG 不一致，首个差异 {first:?}"
            );
        }
    }

    /// 越界页两条路径都要报错，不能静默返回空位图。
    #[test]
    fn bgra_rejects_out_of_range_page() {
        let doc = open(&fixture("sample-cjk.pdf")).expect("打开样张");
        assert!(doc.render_page_bgra(doc.page_count(), 1.0).is_err());
    }

    /// 双栏样张的文本层必须完整可读。
    ///
    /// 这份样张是手写的（`tests/fixtures/make_two_column_pdf.py`），专门编码
    /// 双栏/跨栏续段/短发冒号行/小字脚注四种判据形状。段落判定的测试全靠它，
    /// 所以这里先钉住两件事：① 文本层真的能读出来（不是空页），且整页字符都在
    /// （丢行会让段落判断静默偏掉）；② 那几行关键文本还在——跨栏续行、
    /// 短发冒号行、小字脚注，否则后面的测试会退化成恒真。
    #[test]
    fn two_column_fixture_keeps_its_whole_text_layer() {
        let doc = open(&fixture("sample-two-column.pdf")).expect("打开双栏样张");
        let chars = doc.page_text_chars(0).expect("读取字符");
        let text: String = chars.iter().map(|c| c.ch).collect();

        for needle in [
            "Two-Column Layout",
            "and its last line ends with no punctuation at",
            "no indent, so it is the same one:",
            "Delta starts after a line that only ended in a colon",
            "much smaller size and must never join",
        ] {
            assert!(text.contains(needle), "文本层缺了 {needle:?}");
        }

        // 字符总数是"整页文本都在"的廉价代理：47 行约 2.3k 字符，
        // 丢一行大约少 45 个，会掉出这个带。不用"按 y 聚类数行"——
        // 同一行里 `A` 与 `.` 的字形盒顶差 5pt 以上，与 12pt 行距太近，
        // 按几何聚类会把相邻行并成一行（实测 47 行会数成 39 行）。
        // 改样张文字时，这个带要一起改。
        assert!(
            (2280..=2340).contains(&chars.len()),
            "样张字符数应在 2280..=2340（47 行），实得 {}",
            chars.len()
        );
    }
}
