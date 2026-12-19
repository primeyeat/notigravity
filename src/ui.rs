use crate::hook::{ToastPayload, ToastStatus};
use crate::slots::SlotGuard;
use crate::sound::ActiveSound;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_LAYER_PARAMETERS, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, TrackMouseEvent, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY,
    VK_CONTROL, VK_K, VK_RETURN,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, EnumWindows, GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    KillTimer, LoadCursorW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, GW_OWNER, HICON, IDC_HAND, MSG, SPI_GETWORKAREA,
    SW_HIDE, SW_RESTORE, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA,
    WM_DESTROY, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::Win32::System::Threading::AttachThreadInput;

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_ANIM: usize = 1;
const CARD_WIDTH_DIP: f32 = 380.0;
const SHADOW_PAD_DIP: f32 = 16.0;
const CORNER_RADIUS_DIP: f32 = 10.0;
const ROLL_IN_SEC: f64 = 0.28;
const ROLL_OUT_SEC: f64 = 0.22;

#[derive(Clone, Copy)]
struct Theme {
    accent: D2D1_COLOR_F,
    badge_bg: D2D1_COLOR_F,
    badge_text: &'static str,
    hold_sec: f64,
}

fn theme_for(status: ToastStatus) -> Theme {
    match status {
        ToastStatus::Finished => Theme {
            accent: rgba(0x4A, 0xDE, 0x80, 1.0),
            badge_bg: rgba(0x1F, 0x3A, 0x2B, 1.0),
            badge_text: "DONE",
            hold_sec: 6.0,
        },
        ToastStatus::Question => Theme {
            accent: rgba(0x60, 0xA5, 0xFA, 1.0),
            badge_bg: rgba(0x1E, 0x31, 0x48, 1.0),
            badge_text: "QUESTION",
            hold_sec: 8.5,
        },
        ToastStatus::Paused => Theme {
            accent: rgba(0xFB, 0xBF, 0x24, 1.0),
            badge_bg: rgba(0x42, 0x33, 0x18, 1.0),
            badge_text: "PAUSED",
            hold_sec: 7.5,
        },
        ToastStatus::Blocked => Theme {
            accent: rgba(0xF8, 0x71, 0x71, 1.0),
            badge_bg: rgba(0x44, 0x20, 0x24, 1.0),
            badge_text: "BLOCKED",
            hold_sec: 8.5,
        },
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn to_wide_no_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().collect()
}

fn qpc_now() -> i64 {
    let mut v = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut v);
    }
    v
}

fn qpc_freq() -> f64 {
    let mut f = 1i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut f);
    }
    f as f64
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    RollIn,
    Hold,
    RollOut,
}

#[allow(dead_code)]
struct ToastState {
    hwnd: HWND,
    payload: ToastPayload,
    theme: Theme,
    dpi: f32,
    scale: f32,
    win_w_px: i32,
    win_h_px: i32,
    card_w_dip: f32,
    card_h_dip: f32,
    close_rect_px: RECT,

    x_px: i32,
    hidden_y_px: f64,
    target_y_px: f64,
    current_y_px: f64,
    current_alpha: u8,

    phase: Phase,
    phase_start_qpc: i64,
    hold_elapsed_sec: f64,
    last_tick_qpc: i64,
    qpc_freq: f64,

    is_hovered: bool,
    close_hovered: bool,
    tracking_mouse: bool,
    teleport_on_exit: bool,

    // GDI/D2D retained resources
    mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    icon_bitmap: Option<ID2D1Bitmap>,

    header_layout: IDWriteTextLayout,
    badge_layout: IDWriteTextLayout,
    title_layout: IDWriteTextLayout,
    body_layout: IDWriteTextLayout,
    badge_width_dip: f32,
    title_height_dip: f32,
}

impl Drop for ToastState {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.0.is_null() {
                if !self.old_obj.0.is_null() {
                    SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.dib.0.is_null() {
                    let _ = DeleteObject(self.dib);
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

pub fn show_toast(payload: ToastPayload) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        timeBeginPeriod(1);
    }

    let _slot = SlotGuard::acquire();
    let _sound = ActiveSound::play(payload.status);

    let mut pending_teleport: Option<String> = None;

    if let Ok(mut state) = create_state(payload, _slot.index) {
        unsafe {
            let class_name = w!("AntigravityNotifyOverlayClass");
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class_name,
                w!("Antigravity Notification"),
                WS_POPUP,
                state.x_px,
                state.hidden_y_px.round() as i32,
                state.win_w_px,
                state.win_h_px,
                None,
                None,
                hinstance,
                None,
            )
            .unwrap_or_default();

            if !hwnd.0.is_null() {
                state.hwnd = hwnd;
                let state_ptr = &mut state as *mut ToastState;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

                let _ = render_surface(&mut state);
                present_layered(&state);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                SetTimer(hwnd, TIMER_ANIM, 8, None);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).into() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if state.teleport_on_exit {
                    pending_teleport = Some(state.payload.search_query.clone());
                }
            }
        }
    }

    if let Some(query) = pending_teleport {
        unsafe {
            teleport_to_conversation(&query);
        }
    }

    unsafe {
        timeEndPeriod(1);
        CoUninitialize();
    }
}

fn create_state(payload: ToastPayload, slot_index: usize) -> windows::core::Result<ToastState> {
    unsafe {
        let dpi = GetDpiForSystem().max(96) as f32;
        let scale = dpi / 96.0;
        let theme = theme_for(payload.status);

        let d2d_factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

        let header_fmt = create_text_format(
            &dwrite_factory,
            11.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_WORD_WRAPPING_NO_WRAP,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let badge_fmt = create_text_format(
            &dwrite_factory,
            9.5,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_WORD_WRAPPING_NO_WRAP,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let title_fmt = create_text_format(
            &dwrite_factory,
            13.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_WORD_WRAPPING_WRAP,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
        )?;
        let body_fmt = create_text_format(
            &dwrite_factory,
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_WORD_WRAPPING_WRAP,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
        )?;
        body_fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 17.0, 13.5)?;

        // Measure badge width
        let badge_w_str = to_wide_no_null(theme.badge_text);
        let badge_layout = dwrite_factory.CreateTextLayout(&badge_w_str, &badge_fmt, 120.0, 18.0)?;
        let mut badge_metrics = Default::default();
        badge_layout.GetMetrics(&mut badge_metrics)?;
        let badge_width_dip = (badge_metrics.width + 14.0).max(46.0);
        badge_layout.SetMaxWidth(badge_width_dip)?;

        // Content area inside card: left accent (4) + left pad (12) + right pad (12) = 28
        let content_w = CARD_WIDTH_DIP - 28.0;
        let header_max_w = (content_w - 24.0 - badge_width_dip - 32.0).max(60.0);

        let header_str = if payload.project.is_empty() {
            "Antigravity".to_string()
        } else {
            format!("Antigravity  \u{00B7}  {}", payload.project)
        };
        let header_w_str = to_wide_no_null(&header_str);
        let header_layout =
            dwrite_factory.CreateTextLayout(&header_w_str, &header_fmt, header_max_w, 20.0)?;
        apply_ellipsis(&dwrite_factory, &header_fmt, &header_layout)?;

        let title_w_str = to_wide_no_null(&payload.title);
        let title_layout =
            dwrite_factory.CreateTextLayout(&title_w_str, &title_fmt, content_w - 4.0, 40.0)?;
        apply_ellipsis(&dwrite_factory, &title_fmt, &title_layout)?;
        let mut title_metrics = Default::default();
        title_layout.GetMetrics(&mut title_metrics)?;
        let title_height_dip = title_metrics.height.clamp(18.0, 40.0);

        let body_w_str = to_wide_no_null(&payload.body);
        let body_layout =
            dwrite_factory.CreateTextLayout(&body_w_str, &body_fmt, content_w - 4.0, 54.0)?;
        apply_ellipsis(&dwrite_factory, &body_fmt, &body_layout)?;
        let mut body_metrics = Default::default();
        body_layout.GetMetrics(&mut body_metrics)?;
        let body_height_dip = body_metrics.height.clamp(17.0, 54.0);

        // Total card height in DIPs: top pad(11) + header(20) + gap(6) + title + gap(4) + body + bottom pad(13)
        let card_h_dip = (11.0 + 20.0 + 6.0 + title_height_dip + 4.0 + body_height_dip + 13.0).ceil();
        let win_w_dip = CARD_WIDTH_DIP + SHADOW_PAD_DIP * 2.0;
        let win_h_dip = card_h_dip + SHADOW_PAD_DIP * 2.0;

        let win_w_px = (win_w_dip * scale).ceil() as i32;
        let win_h_px = (win_h_dip * scale).ceil() as i32;

        // Close button hit rect in pixels
        let close_x_dip = SHADOW_PAD_DIP + CARD_WIDTH_DIP - 10.0 - 22.0;
        let close_y_dip = SHADOW_PAD_DIP + 10.0;
        let close_rect_px = RECT {
            left: (close_x_dip * scale).floor() as i32,
            top: (close_y_dip * scale).floor() as i32,
            right: ((close_x_dip + 22.0) * scale).ceil() as i32,
            bottom: ((close_y_dip + 22.0) * scale).ceil() as i32,
        };

        // Allocate 32-bit PBGRA top-down DIBSection
        let mem_dc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: win_w_px,
                biHeight: -win_h_px, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr = std::ptr::null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)?;
        let old_obj = SelectObject(mem_dc, dib);

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = d2d_factory.CreateDCRenderTarget(&rt_props)?;
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

        let icon_bitmap = load_antigravity_icon(&rt);

        // Compute top-center coordinates in work area
        let mut work_area = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work_area as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let x_px = work_area.left + ((work_area.right - work_area.left - win_w_px) / 2);
        let top_margin_px = (10.0 * scale) as f64 - (SHADOW_PAD_DIP * scale) as f64;
        let slot_step_px = ((card_h_dip + 8.0) * scale) as f64;
        let target_y_px = work_area.top as f64 + top_margin_px + (slot_index as f64 * slot_step_px);
        let hidden_y_px = work_area.top as f64 - win_h_px as f64 - (8.0 * scale) as f64;

        let now = qpc_now();

        Ok(ToastState {
            hwnd: HWND::default(),
            payload,
            theme,
            dpi,
            scale,
            win_w_px,
            win_h_px,
            card_w_dip: CARD_WIDTH_DIP,
            card_h_dip,
            close_rect_px,
            x_px,
            hidden_y_px,
            target_y_px,
            current_y_px: hidden_y_px,
            current_alpha: 0,
            phase: Phase::RollIn,
            phase_start_qpc: now,
            hold_elapsed_sec: 0.0,
            last_tick_qpc: now,
            qpc_freq: qpc_freq(),
            is_hovered: false,
            close_hovered: false,
            tracking_mouse: false,
            teleport_on_exit: false,
            mem_dc,
            dib,
            old_obj,
            d2d_factory,
            dwrite_factory,
            rt,
            icon_bitmap,
            header_layout,
            badge_layout,
            title_layout,
            body_layout,
            badge_width_dip,
            title_height_dip,
        })
    }
}

unsafe fn create_text_format(
    factory: &IDWriteFactory,
    size_dip: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    wrapping: windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    p_align: windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    let fmt = factory.CreateTextFormat(
        w!("Segoe UI"),
        None,
        weight,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size_dip,
        w!("en-us"),
    )?;
    fmt.SetWordWrapping(wrapping)?;
    fmt.SetTextAlignment(align)?;
    fmt.SetParagraphAlignment(p_align)?;
    Ok(fmt)
}

unsafe fn apply_ellipsis(
    factory: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    layout: &IDWriteTextLayout,
) -> windows::core::Result<()> {
    let sign = factory.CreateEllipsisTrimmingSign(fmt)?;
    let trimming = DWRITE_TRIMMING {
        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        delimiter: 0,
        delimiterCount: 0,
    };
    layout.SetTrimming(&trimming, &sign)
}

unsafe fn load_antigravity_icon(rt: &ID2D1DCRenderTarget) -> Option<ID2D1Bitmap> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")?;
    let exe_path = PathBuf::from(local_app_data)
        .join("Programs")
        .join("antigravity")
        .join("Antigravity.exe");
    if !exe_path.exists() {
        return None;
    }

    let wide = to_wide(exe_path.to_str()?);
    let mut large_icon = HICON::default();
    let count = ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut large_icon), None, 1);
    if count == 0 || large_icon.0.is_null() {
        return None;
    }

    let result = (|| -> windows::core::Result<ID2D1Bitmap> {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let wic_bmp = wic.CreateBitmapFromHICON(large_icon)?;
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            &wic_bmp,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        rt.CreateBitmapFromWicBitmap(&converter, None)
    })();

    let _ = DestroyIcon(large_icon);
    result.ok()
}

unsafe fn render_surface(state: &mut ToastState) -> windows::core::Result<()> {
    let bind_rect = RECT {
        left: 0,
        top: 0,
        right: state.win_w_px,
        bottom: state.win_h_px,
    };
    state.rt.BindDC(state.mem_dc, &bind_rect)?;
    state.rt.BeginDraw();
    state.rt.Clear(Some(&D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    }));

    let card_left = SHADOW_PAD_DIP;
    let card_top = SHADOW_PAD_DIP;
    let card_rect = D2D_RECT_F {
        left: card_left,
        top: card_top,
        right: card_left + state.card_w_dip,
        bottom: card_top + state.card_h_dip,
    };
    let card_rr = D2D1_ROUNDED_RECT {
        rect: card_rect,
        radiusX: CORNER_RADIUS_DIP,
        radiusY: CORNER_RADIUS_DIP,
    };

    // Soft multi-pass drop shadow
    let shadow_layers: &[(f32, f32, f32)] = &[
        (10.0, 5.0, 0.045),
        (7.0, 4.0, 0.065),
        (4.5, 3.0, 0.090),
        (2.5, 2.0, 0.120),
        (1.0, 1.0, 0.160),
    ];
    for &(expand, dy, alpha) in shadow_layers {
        let brush = state.rt.CreateSolidColorBrush(&rgba(0, 0, 0, alpha), None)?;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: card_rect.left - expand,
                top: card_rect.top - expand + dy,
                right: card_rect.right + expand,
                bottom: card_rect.bottom + expand + dy,
            },
            radiusX: CORNER_RADIUS_DIP + expand * 0.6,
            radiusY: CORNER_RADIUS_DIP + expand * 0.6,
        };
        state.rt.FillRoundedRectangle(&rr, &brush);
    }

    // Card background
    let bg_brush = state.rt.CreateSolidColorBrush(&rgba(0x1C, 0x1C, 0x1F, 0.96), None)?;
    state.rt.FillRoundedRectangle(&card_rr, &bg_brush);

    // Left accent bar clipped cleanly to card rounded geometry
    let card_geom = state.d2d_factory.CreateRoundedRectangleGeometry(&card_rr)?;
    let layer = state.rt.CreateLayer(None)?;
    let layer_params = D2D1_LAYER_PARAMETERS {
        contentBounds: card_rect,
        geometricMask: std::mem::ManuallyDrop::new(Some(card_geom.cast()?)),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
        opacity: 1.0,
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: Default::default(),
    };
    state.rt.PushLayer(&layer_params, &layer);
    let accent_brush = state.rt.CreateSolidColorBrush(&state.theme.accent, None)?;
    state.rt.FillRectangle(
        &D2D_RECT_F {
            left: card_rect.left,
            top: card_rect.top,
            right: card_rect.left + 4.0,
            bottom: card_rect.bottom,
        },
        &accent_brush,
    );
    state.rt.PopLayer();
    let _ = std::mem::ManuallyDrop::into_inner(layer_params.geometricMask);
    let _ = std::mem::ManuallyDrop::into_inner(layer_params.opacityBrush);

    // Subtle crisp border
    let border_brush = state.rt.CreateSolidColorBrush(&rgba(0xFF, 0xFF, 0xFF, 0.16), None)?;
    state.rt.DrawRoundedRectangle(&card_rr, &border_brush, 1.0, None);

    // Header row
    let content_x = card_left + 16.0;
    let header_y = card_top + 11.0;

    let mut text_x = content_x;
    if let Some(bmp) = &state.icon_bitmap {
        let icon_rect = D2D_RECT_F {
            left: content_x,
            top: header_y + 2.0,
            right: content_x + 16.0,
            bottom: header_y + 18.0,
        };
        state.rt.DrawBitmap(
            bmp,
            Some(&icon_rect),
            1.0,
            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        text_x += 23.0;
    }

    let header_brush = state.rt.CreateSolidColorBrush(&rgba(0xA1, 0xA1, 0xAA, 1.0), None)?;
    state.rt.DrawTextLayout(
        D2D_POINT_2F {
            x: text_x,
            y: header_y,
        },
        &state.header_layout,
        &header_brush,
        Default::default(),
    );

    // Close button (top-right inside card)
    let close_x = card_rect.right - 10.0 - 22.0;
    let close_y = card_top + 10.0;
    if state.close_hovered {
        let hover_bg = state.rt.CreateSolidColorBrush(&rgba(0xFF, 0xFF, 0xFF, 0.14), None)?;
        state.rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: close_x,
                    top: close_y,
                    right: close_x + 22.0,
                    bottom: close_y + 22.0,
                },
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &hover_bg,
        );
    }
    let close_col = if state.close_hovered {
        rgba(0xFF, 0xFF, 0xFF, 1.0)
    } else {
        rgba(0x8E, 0x8E, 0x93, 1.0)
    };
    let close_brush = state.rt.CreateSolidColorBrush(&close_col, None)?;
    let cx = close_x + 11.0;
    let cy = close_y + 11.0;
    let r = 4.2;
    state.rt.DrawLine(
        D2D_POINT_2F { x: cx - r, y: cy - r },
        D2D_POINT_2F { x: cx + r, y: cy + r },
        &close_brush,
        1.35,
        None,
    );
    state.rt.DrawLine(
        D2D_POINT_2F { x: cx + r, y: cy - r },
        D2D_POINT_2F { x: cx - r, y: cy + r },
        &close_brush,
        1.35,
        None,
    );

    // Status pill badge
    let badge_x = close_x - 8.0 - state.badge_width_dip;
    let badge_y = header_y + 1.0;
    let badge_bg_brush = state.rt.CreateSolidColorBrush(&state.theme.badge_bg, None)?;
    state.rt.FillRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: badge_x,
                top: badge_y,
                right: badge_x + state.badge_width_dip,
                bottom: badge_y + 18.0,
            },
            radiusX: 4.5,
            radiusY: 4.5,
        },
        &badge_bg_brush,
    );
    state.rt.DrawTextLayout(
        D2D_POINT_2F {
            x: badge_x,
            y: badge_y,
        },
        &state.badge_layout,
        &accent_brush,
        Default::default(),
    );

    // Title
    let title_y = header_y + 20.0 + 6.0;
    let title_brush = state.rt.CreateSolidColorBrush(&rgba(0xFA, 0xFA, 0xFA, 1.0), None)?;
    state.rt.DrawTextLayout(
        D2D_POINT_2F {
            x: content_x,
            y: title_y,
        },
        &state.title_layout,
        &title_brush,
        Default::default(),
    );

    // Body
    let body_y = title_y + state.title_height_dip + 4.0;
    let body_brush = state.rt.CreateSolidColorBrush(&rgba(0xC8, 0xC8, 0xD0, 1.0), None)?;
    state.rt.DrawTextLayout(
        D2D_POINT_2F {
            x: content_x,
            y: body_y,
        },
        &state.body_layout,
        &body_brush,
        Default::default(),
    );

    state.rt.EndDraw(None, None)
}

unsafe fn present_layered(state: &ToastState) {
    let pt_dst = POINT {
        x: state.x_px,
        y: state.current_y_px.round() as i32,
    };
    let pt_src = POINT { x: 0, y: 0 };
    let size = SIZE {
        cx: state.win_w_px,
        cy: state.win_h_px,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: state.current_alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(
        state.hwnd,
        None,
        Some(&pt_dst),
        Some(&size),
        state.mem_dc,
        Some(&pt_src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
}

fn ease_out_cubic(t: f64) -> f64 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn ease_in_cubic(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    x * x * x
}

unsafe fn start_roll_out(state: &mut ToastState) {
    if state.phase == Phase::RollOut {
        return;
    }
    state.phase = Phase::RollOut;
    state.phase_start_qpc = qpc_now();
}

unsafe fn on_timer(state: &mut ToastState) {
    let now = qpc_now();
    let dt = ((now - state.last_tick_qpc) as f64 / state.qpc_freq).clamp(0.0, 0.1);
    state.last_tick_qpc = now;

    match state.phase {
        Phase::RollIn => {
            let elapsed = (now - state.phase_start_qpc) as f64 / state.qpc_freq;
            let t = (elapsed / ROLL_IN_SEC).clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            state.current_y_px = state.hidden_y_px + (state.target_y_px - state.hidden_y_px) * e;
            state.current_alpha = ((elapsed / 0.18).clamp(0.0, 1.0) * 255.0).round() as u8;
            present_layered(state);
            if t >= 1.0 {
                state.phase = Phase::Hold;
                state.current_y_px = state.target_y_px;
                state.current_alpha = 255;
                present_layered(state);
            }
        }
        Phase::Hold => {
            if !state.is_hovered {
                state.hold_elapsed_sec += dt;
                if state.hold_elapsed_sec >= state.theme.hold_sec {
                    start_roll_out(state);
                }
            }
        }
        Phase::RollOut => {
            let elapsed = (now - state.phase_start_qpc) as f64 / state.qpc_freq;
            let t = (elapsed / ROLL_OUT_SEC).clamp(0.0, 1.0);
            let e = ease_in_cubic(t);
            state.current_y_px = state.target_y_px + (state.hidden_y_px - state.target_y_px) * e;
            state.current_alpha = ((1.0 - (elapsed / 0.18).clamp(0.0, 1.0)) * 255.0).round() as u8;
            present_layered(state);
            if t >= 1.0 {
                let _ = KillTimer(state.hwnd, TIMER_ANIM);
                let _ = DestroyWindow(state.hwnd);
            }
        }
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

unsafe fn find_antigravity_window() -> Option<HWND> {
    let mut target_pids = Vec::new();
    if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if name.eq_ignore_ascii_case("Antigravity.exe") {
                    target_pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }

    if target_pids.is_empty() {
        return None;
    }

    struct SearchCtx {
        pids: Vec<u32>,
        found: HWND,
    }
    let mut ctx = SearchCtx {
        pids: target_pids,
        found: HWND::default(),
    };

    unsafe extern "system" fn enum_cb(
        hwnd: HWND,
        lparam: LPARAM,
    ) -> windows::Win32::Foundation::BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx);
        if IsWindowVisible(hwnd).as_bool()
            && GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null()
            && GetWindowTextLengthW(hwnd) > 0
        {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if ctx.pids.contains(&pid) {
                ctx.found = hwnd;
                return false.into();
            }
        }
        true.into()
    }

    let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut SearchCtx as isize));
    if ctx.found.0.is_null() {
        None
    } else {
        Some(ctx.found)
    }
}

unsafe fn bring_to_foreground(target: HWND) -> bool {
    if IsIconic(target).as_bool() {
        let _ = ShowWindow(target, SW_RESTORE);
    }

    let fg = GetForegroundWindow();
    let fg_tid = if !fg.0.is_null() {
        GetWindowThreadProcessId(fg, None)
    } else {
        0
    };
    let my_tid = GetCurrentThreadId();
    let attached = fg_tid != 0 && fg_tid != my_tid && AttachThreadInput(my_tid, fg_tid, true).as_bool();

    let _ = BringWindowToTop(target);
    let _ = SetForegroundWindow(target);

    if attached {
        let _ = AttachThreadInput(my_tid, fg_tid, false);
    }

    for _ in 0..40 {
        if GetForegroundWindow() == target {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    GetForegroundWindow() == target
}

unsafe fn get_window_title(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, &mut buf);
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

/// Checks if Antigravity's current window title (which truncates around 24 chars with `...`)
/// already matches the target conversation title.
fn window_already_on_chat(win_title: &str, query: &str) -> bool {
    let wt = win_title.trim().to_lowercase();
    let q = query.trim().to_lowercase();
    if wt.is_empty() || q.is_empty() {
        return false;
    }
    if wt == q {
        return true;
    }
    if let Some(prefix) = wt.strip_suffix("...") {
        let p = prefix.trim();
        if p.chars().count() >= 10 && q.starts_with(p) {
            return true;
        }
    }
    false
}

fn vk_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as u16 };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_input(code_unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: code_unit,
                dwFlags: if key_up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

unsafe fn send_inputs(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe fn press_chord(modifier: VIRTUAL_KEY, key: VIRTUAL_KEY) {
    send_inputs(&[
        vk_input(modifier, false),
        vk_input(key, false),
        vk_input(key, true),
        vk_input(modifier, true),
    ]);
}

unsafe fn press_key(key: VIRTUAL_KEY) {
    send_inputs(&[vk_input(key, false), vk_input(key, true)]);
}

unsafe fn teleport_to_conversation(search_query: &str) {
    let Some(target) = find_antigravity_window() else {
        return;
    };
    if !bring_to_foreground(target) {
        return;
    }

    let query = search_query.trim();
    if query.is_empty() {
        return;
    }

    // Already viewing this conversation -> done instantly!
    let before_title = get_window_title(target);
    if window_already_on_chat(&before_title, query) {
        return;
    }

    if GetForegroundWindow() != target {
        return;
    }

    // Open Conversations palette (Ctrl + K) in one atomic batch
    press_chord(VK_CONTROL, VK_K);
    std::thread::sleep(std::time::Duration::from_millis(10));
    if GetForegroundWindow() != target {
        return;
    }

    // Type the entire title in one atomic burst (0ms, clipboard-safe)
    let utf16: Vec<u16> = query.encode_utf16().collect();
    let mut batch = Vec::with_capacity(utf16.len() * 2);
    for unit in utf16 {
        batch.push(unicode_input(unit, false));
        batch.push(unicode_input(unit, true));
    }
    send_inputs(&batch);

    // Speedrun ~26ms path + progressive self-verifying fallback if a frame lags
    for wait_ms in [16u64, 25u64, 55u64, 110u64] {
        std::thread::sleep(std::time::Duration::from_millis(wait_ms));
        if GetForegroundWindow() != target {
            return;
        }
        if get_window_title(target) != before_title {
            return;
        }
        press_key(VK_RETURN);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ToastState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_ANIM {
                on_timer(state);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            state.is_hovered = true;
            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    state.tracking_mouse = true;
                }
            }
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let over_close = pt_in_rect(state.close_rect_px, x, y);
            if over_close != state.close_hovered {
                state.close_hovered = over_close;
                let _ = render_surface(state);
                present_layered(state);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.is_hovered = false;
            state.tracking_mouse = false;
            if state.close_hovered {
                state.close_hovered = false;
                let _ = render_surface(state);
                present_layered(state);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let over_close = pt_in_rect(state.close_rect_px, x, y);
            if !over_close {
                let _ = KillTimer(hwnd, TIMER_ANIM);
                let _ = ShowWindow(hwnd, SW_HIDE);
                let query = state.payload.search_query.clone();
                teleport_to_conversation(&query);
                let _ = DestroyWindow(hwnd);
            } else {
                start_roll_out(state);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
