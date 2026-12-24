//! Quitting the whole app (`before-quit` and the per-window confirmations it
//! starts). Every window with unsaved work asks in turn; Cancel in any of them
//! calls the quit off. The Mac's Quit, the Dock's, logging out and "restart to
//! install" all come here, where a window's own close button closes just it.

use eframe::egui::{self, ViewportCommand as Cmd, ViewportId};

use super::{App, CloseRequest, Tab};

impl App {
    /// Closing would lose `t`'s changes. Co-edited documents stay saved for
    /// rejoining; one with another live view asks only in the last to go.
    pub(super) fn holds_up_close(&self, t: &Tab) -> bool {
        if !t.editor.dirty || t.collab.is_some() {
            return false;
        }
        if !self.quitting {
            return !self.has_peer_elsewhere(t);
        }
        // Every view goes in a quit: one that has been answered for is enough.
        let same = |o: &Tab| t.link.is_some() && o.uid != t.uid && o.link == t.link;
        !self.others.iter().any(|w| w.allow_close && w.tabs.iter().any(same)) && !(self.allow_close && self.tabs.iter().any(same))
    }

    /// Quit once every window with unsaved work has been answered for.
    pub(super) fn request_quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.request_repaint();
    }

    /// The person backed out: nothing closes, and nothing waits to.
    pub(super) fn cancel_quit(&mut self) {
        if std::mem::take(&mut self.quitting) {
            self.allow_close = false;
            for w in &mut self.others {
                w.allow_close = false;
            }
            self.updater.keep_running();
        }
    }

    /// After the windows are drawn (the main window's state is in place).
    pub(super) fn quit_step(&mut self, ctx: &egui::Context) {
        if self.updater.wants_restart() && !self.quitting {
            self.request_quit(ctx);
        }
        #[cfg(target_os = "macos")]
        {
            if mac::ASKED.swap(false, std::sync::atomic::Ordering::Relaxed) {
                self.request_quit(ctx);
            }
            let unsaved = self.downfile_unsaved() || self.all_tabs().any(|t| t.editor.dirty && t.collab.is_none());
            mac::UNSAVED.store(unsaved && !self.quit_ok, std::sync::atomic::Ordering::Relaxed);
        }
        if !self.quitting || self.quit_ok || self.confirm_close.is_some() || self.others.iter().any(|w| w.confirm_close.is_some()) || self.downfiles.iter().any(|w| w.asking) {
            return;
        }
        let waiting = |app: &App, tabs: &[Tab], allowed: bool| !allowed && tabs.iter().any(|t| app.holds_up_close(t));
        let window = if waiting(self, &self.tabs, self.allow_close) {
            self.confirm_close = Some(CloseRequest::Window);
            ViewportId::ROOT
        } else if let Some(i) = self.others.iter().position(|w| waiting(self, &w.tabs, w.allow_close)) {
            self.others[i].confirm_close = Some(CloseRequest::Window);
            super::windows::viewport_id(self.others[i].id)
        } else if let Some(w) = self.downfiles.iter_mut().find(|w| w.tab.editor.dirty && !w.let_go) {
            w.asking = true;
            w.viewport()
        } else {
            self.quit_ok = true;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, Cmd::Close);
            return;
        };
        ctx.send_viewport_cmd_to(window, Cmd::Minimized(false));
        ctx.send_viewport_cmd_to(window, Cmd::Focus);
        ctx.request_repaint_of(window);
    }
}

/// `applicationShouldTerminate:`, which winit's app delegate doesn't have:
/// without it the Dock's Quit and logging out end the app on the spot.
#[cfg(target_os = "macos")]
pub mod mac {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    use eframe::egui;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};

    /// Something would be lost by ending now.
    pub static UNSAVED: AtomicBool = AtomicBool::new(false);
    /// macOS asked to quit and was told to wait.
    pub static ASKED: AtomicBool = AtomicBool::new(false);
    static CTX: OnceLock<egui::Context> = OnceLock::new();

    extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        const CANCEL: usize = 0;
        const NOW: usize = 1;
        if !UNSAVED.load(Ordering::Relaxed) {
            return NOW;
        }
        ASKED.store(true, Ordering::Relaxed);
        if let Some(ctx) = CTX.get() {
            ctx.request_repaint();
        }
        CANCEL
    }

    pub fn install(ctx: &egui::Context) {
        let Some(m) = objc2::MainThreadMarker::new() else { return };
        if CTX.set(ctx.clone()).is_err() {
            return;
        }
        let app = objc2_app_kit::NSApplication::sharedApplication(m);
        // SAFETY: the method has the signature AppKit calls it with (an object
        // in, NSUInteger out), and is added only if the class has none.
        unsafe {
            let delegate: *mut AnyObject = objc2::msg_send![&*app, delegate];
            if let Some(d) = delegate.as_ref() {
                let class: *const AnyClass = d.class();
                let f: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize = should_terminate;
                objc2::ffi::class_addMethod(class as *mut AnyClass, objc2::sel!(applicationShouldTerminate:), std::mem::transmute::<_, Imp>(f), c"Q@:@".as_ptr());
            }
        }
    }
}
