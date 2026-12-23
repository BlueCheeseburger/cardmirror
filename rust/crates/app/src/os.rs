//! The few things asked of the operating system directly: where the pointer
//! is while another app's drag is over the window (which sends no pointer
//! moves), dragging a file out, and the print dialog.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use eframe::egui;

/// The pointer in the window's own points.
pub fn pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
    let last = ctx.input(|i| i.pointer.latest_pos());
    if crate::testdrive::on() {
        return last;
    }
    let (inner, ppp) = (ctx.input(|i| i.viewport().inner_rect), ctx.pixels_per_point());
    match (screen_pointer(ppp, ctx.zoom_factor()), inner) {
        (Some(p), Some(r)) => Some((p - r.min).to_pos2()),
        _ => last,
    }
}

#[cfg(target_os = "macos")]
fn screen_pointer(_ppp: f32, zoom: f32) -> Option<egui::Pos2> {
    let mtm = objc2::MainThreadMarker::new()?;
    let p = objc2_app_kit::NSEvent::mouseLocation();
    // Up from the bottom of the first screen, which is the one others are placed by.
    let main = objc2_app_kit::NSScreen::screens(mtm).firstObject()?.frame();
    Some(egui::pos2(p.x as f32, (main.size.height - p.y) as f32) / zoom)
}

#[cfg(windows)]
fn screen_pointer(ppp: f32, _zoom: f32) -> Option<egui::Pos2> {
    #[repr(C)]
    struct Point(i32, i32);
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(p: *mut Point) -> i32;
    }
    let mut p = Point(0, 0);
    // SAFETY: the call only writes the point.
    (unsafe { GetCursorPos(&mut p) } != 0).then(|| egui::pos2(p.0 as f32, p.1 as f32) / ppp)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn screen_pointer(_ppp: f32, _zoom: f32) -> Option<egui::Pos2> {
    None
}

// ---- A file dragged out into another app (`file-drag.ts`) ----

/// The system has the mouse: it was handed a file to drag, and the button's
/// release goes to wherever that is dropped, never to this app.
static DRAGGING: AtomicBool = AtomicBool::new(false);
static LET_GO: Mutex<Option<egui::Context>> = Mutex::new(None);

/// Hand `path` to the system's own drag, to be dropped on another app. The
/// mouse button is still down. False when it couldn't start.
pub fn drag_file(ctx: &egui::Context, path: &Path) -> bool {
    !crate::testdrive::on() && start_drag(ctx, path)
}

pub fn start_drag(ctx: &egui::Context, path: &Path) -> bool {
    if !path.is_file() || DRAGGING.swap(true, Ordering::Relaxed) {
        return false;
    }
    *LET_GO.lock().unwrap() = Some(ctx.clone());
    let started = start_file_drag(path);
    if !started {
        file_drag_over();
    }
    started
}

/// Whether files can be dragged out here at all.
pub const CAN_DRAG_FILES: bool = cfg!(any(windows, target_os = "macos"));

fn file_drag_over() {
    DRAGGING.store(false, Ordering::Relaxed);
    if let Some(ctx) = LET_GO.lock().unwrap().as_ref() {
        ctx.request_repaint();
    }
}

/// Tell egui the button is up once such a drag is over, and keep the file
/// being dragged from counting as one dragged in.
pub fn fix_input(raw: &mut egui::RawInput) {
    // Should the system not say that it is over, a button that is up does.
    #[cfg(target_os = "macos")]
    if DRAGGING.load(Ordering::Relaxed) && objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 0 {
        DRAGGING.store(false, Ordering::Relaxed);
    }
    if DRAGGING.load(Ordering::Relaxed) {
        raw.hovered_files.clear();
        raw.dropped_files.clear();
    } else if LET_GO.lock().unwrap().take().is_some() {
        if crate::testdrive::on() {
            println!("the drag is over");
        }
        let pos = egui::pos2(-1.0, -1.0);
        raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: raw.modifiers });
        raw.events.push(egui::Event::PointerGone);
    }
}

#[cfg(target_os = "macos")]
fn start_file_drag(path: &Path) -> bool {
    mac::drag(path).is_some()
}

#[cfg(windows)]
fn start_file_drag(path: &Path) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    type Obj = *mut *const [*const c_void; 4];
    #[link(name = "shell32")]
    extern "system" {
        fn SHCreateItemFromParsingName(path: *const u16, bind: *mut c_void, iid: *const Guid, out: *mut Obj) -> i32;
        fn SHDoDragDrop(hwnd: *mut c_void, data: Obj, source: *mut c_void, allowed: u32, effect: *mut u32) -> i32;
    }
    const IID_SHELL_ITEM: Guid = Guid(0x43826d1e, 0xe718, 0x42ee, [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe]);
    const BHID_DATA_OBJECT: Guid = Guid(0xb8c0bd9f, 0xed24, 0x455c, [0x83, 0xe6, 0xd5, 0x39, 0x0c, 0x4f, 0xe8, 0xc4]);
    const IID_DATA_OBJECT: Guid = Guid(0x0000010e, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut item, mut data): (Obj, Obj) = (std::ptr::null_mut(), std::ptr::null_mut());
    let mut effect = 0;
    // SAFETY: the calls are made with the documented signatures; `Release` is
    // slot 2 of every COM object and `BindToHandler` slot 3 of `IShellItem`,
    // and each object made here is released once. winit has set OLE up on this
    // thread, which takes files dropped on the window.
    unsafe {
        let release = |o: Obj| {
            let f: extern "system" fn(Obj) -> u32 = std::mem::transmute((**o)[2]);
            f(o);
        };
        if SHCreateItemFromParsingName(wide.as_ptr(), std::ptr::null_mut(), &IID_SHELL_ITEM, &mut item) < 0 || item.is_null() {
            return false;
        }
        let bind: extern "system" fn(Obj, *mut c_void, *const Guid, *const Guid, *mut Obj) -> i32 = std::mem::transmute((**item)[3]);
        let got = bind(item, std::ptr::null_mut(), &BHID_DATA_OBJECT, &IID_DATA_OBJECT, &mut data);
        release(item);
        if got < 0 || data.is_null() {
            return false;
        }
        // Copy or link, never move: the document is open here. Returns once
        // the file is dropped.
        SHDoDragDrop(std::ptr::null_mut(), data, std::ptr::null_mut(), 1 | 4, &mut effect);
        release(data);
    }
    file_drag_over();
    true
}

#[cfg(not(any(windows, target_os = "macos")))]
fn start_file_drag(_path: &Path) -> bool {
    false
}

// ---- Print (`host:print-html`) ----

/// Print a page through the system's print dialog. `Ok(false)`: this computer
/// has no way to, other than opening the page in the browser.
pub fn print_page(html: &Path) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    return mac::load_page(html).map(|_| true).ok_or_else(|| "couldn\u{2019}t open the page".into());
    #[cfg(not(target_os = "macos"))]
    return Ok(browser_window(html));
}

/// Show the dialog for a page that has finished loading. True while one hasn't.
pub fn print_pass() -> bool {
    #[cfg(target_os = "macos")]
    return mac::print_loaded(std::env::var_os("CARDMIRROR_PRINT_TO").filter(|_| crate::testdrive::on()).as_deref().map(Path::new));
    #[cfg(not(target_os = "macos"))]
    false
}

/// The page in a small window of an installed Chromium browser, with a profile
/// of its own, so that it can go straight to the system's dialog; the page
/// prints itself and closes the window.
#[cfg(not(target_os = "macos"))]
fn browser_window(html: &Path) -> bool {
    let profile = std::env::temp_dir().join("cardmirror-print-browser");
    #[cfg(windows)]
    let browsers: Vec<std::path::PathBuf> = ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|d| ["Microsoft/Edge/Application/msedge.exe", "Google/Chrome/Application/chrome.exe"].map(|p| Path::new(&d).join(p)))
        .filter(|p| p.is_file())
        .collect();
    #[cfg(not(windows))]
    let browsers: Vec<std::path::PathBuf> = ["google-chrome-stable", "google-chrome", "chromium", "chromium-browser", "microsoft-edge-stable", "brave-browser"].map(Into::into).into();
    browsers.iter().any(|b| {
        std::process::Command::new(b)
            .arg(format!("--app={}", file_url(html)))
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--disable-print-preview", "--no-first-run", "--no-default-browser-check", "--window-size=480,320"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    })
}

/// A `file:` address, with what a URL can't hold escaped.
pub fn file_url(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from(if p.starts_with('/') { "file://" } else { "file:///" });
    for b in p.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{class, define_class, msg_send, AnyThread, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSPrintInfo, NSPrintOperation, NSWindow};
    use objc2_foundation::{NSArray, NSData, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL};

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "CardMirrorFileDrag"]
        struct Source;

        unsafe impl NSObjectProtocol for Source {}

        unsafe impl NSDraggingSource for Source {
            // A copy, to other apps only: dropped back here it does nothing.
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn mask(&self, _s: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
                if context == NSDraggingContext::OutsideApplication { NSDragOperation::Copy } else { NSDragOperation::None }
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended(&self, _s: &NSDraggingSession, _at: NSPoint, _op: NSDragOperation) {
                super::file_drag_over();
            }
        }
    );

    fn window(app: &NSApplication) -> Option<Retained<NSWindow>> {
        app.keyWindow().or_else(|| app.mainWindow())
    }

    pub fn drag(path: &Path) -> Option<()> {
        let mtm = MainThreadMarker::new()?;
        let app = NSApplication::sharedApplication(mtm);
        let win = window(&app)?;
        let view = win.contentView()?;
        let at = win.mouseLocationOutsideOfEventStream();
        // The frame is drawn from a redraw, not from the mouse event, and the
        // drag has to start from one.
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            at,
            NSEventModifierFlags::empty(),
            0.0,
            win.windowNumber(),
            None,
            0,
            1,
            1.0,
        )?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*url));
        let icon = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(include_bytes!("../assets/file-mark.png")))?;
        let p = view.convertPoint_fromView(at, None);
        let frame = NSRect::new(NSPoint::new(p.x - 16.0, p.y - 16.0), NSSize::new(32.0, 32.0));
        // SAFETY: an image is what a dragging item's contents may be.
        unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
        thread_local!(static SOURCE: RefCell<Option<Retained<Source>>> = const { RefCell::new(None) });
        let source = SOURCE.with(|s| s.borrow_mut().get_or_insert_with(|| unsafe { msg_send![Source::alloc(mtm), init] }).clone());
        view.beginDraggingSessionWithItems_event_source(&NSArray::from_retained_slice(&[item]), &event, ProtocolObject::from_ref(&*source));
        Some(())
    }

    #[link(name = "WebKit", kind = "framework")]
    extern "C" {}

    // The page being printed; kept until the next, since its dialog outlives the call.
    thread_local!(static PAGE: RefCell<Option<(Retained<AnyObject>, bool)>> = const { RefCell::new(None) });

    /// A US Letter page, less its margins, at the size a web page has on it.
    const PAPER: NSRect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(816.0, 1056.0));

    /// Load the page into a web view that is never shown.
    pub fn load_page(html: &Path) -> Option<()> {
        MainThreadMarker::new()?;
        let text = NSString::from_str(&std::fs::read_to_string(html).ok()?);
        // SAFETY: WebKit is linked, and these are WKWebView's methods with
        // their documented types, on the main thread.
        let view: Retained<AnyObject> = unsafe {
            let view: objc2::rc::Allocated<AnyObject> = msg_send![class!(WKWebView), alloc];
            let view: Retained<AnyObject> = msg_send![view, initWithFrame: PAPER];
            let _: Option<Retained<AnyObject>> = msg_send![&*view, loadHTMLString: &*text, baseURL: None::<&NSURL>];
            view
        };
        PAGE.with(|p| *p.borrow_mut() = Some((view, false)));
        Some(())
    }

    /// Once the page is loaded, its dialog (or, for tests, a PDF of it at
    /// `save`). True while it is loading.
    pub fn print_loaded(save: Option<&Path>) -> bool {
        PAGE.with(|p| {
            let mut p = p.borrow_mut();
            let Some((view, done)) = p.as_mut().filter(|p| !p.1) else { return false };
            // SAFETY: as above; the operation is made for this view and run
            // modally for a window of this app.
            unsafe {
                let busy: bool = msg_send![&**view, isLoading];
                if busy {
                    return true;
                }
                *done = true;
                let Some(mtm) = MainThreadMarker::new() else { return false };
                let info: Retained<NSPrintInfo> = msg_send![&*NSPrintInfo::sharedPrintInfo(), copy];
                info.setTopMargin(43.2);
                info.setBottomMargin(43.2);
                info.setLeftMargin(43.2);
                info.setRightMargin(43.2);
                info.setVerticallyCentered(false);
                if let Some(to) = save.and_then(|p| p.to_str()) {
                    let dict: Retained<AnyObject> = msg_send![&*info, dictionary];
                    let url = NSURL::fileURLWithPath(&NSString::from_str(to));
                    let (job, key) = (NSString::from_str("NSPrintSaveJob"), NSString::from_str("NSJobSavingURL"));
                    let _: () = msg_send![&*info, setJobDisposition: &*job];
                    let _: () = msg_send![&*dict, setObject: &*url, forKey: &*key];
                }
                let op: Retained<NSPrintOperation> = msg_send![&**view, printOperationWithPrintInfo: &*info];
                op.setShowsPrintPanel(save.is_none());
                op.setShowsProgressPanel(save.is_none());
                // The view the operation makes has no size of its own.
                if let Some(v) = op.view() {
                    v.setFrame(PAPER);
                }
                if let Some(win) = window(&NSApplication::sharedApplication(mtm)) {
                    op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(&win, None, None, std::ptr::null_mut());
                }
            }
            false
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_address_escapes_spaces_and_accents() {
        assert_eq!(super::file_url(std::path::Path::new("/tmp/1AC é.html")), "file:///tmp/1AC%20%C3%A9.html");
        assert_eq!(super::file_url(std::path::Path::new("C:\\a b.html")), "file:///C:/a%20b.html");
    }
}
