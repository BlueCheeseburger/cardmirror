//! Files the system hands the app: "Open with", a double-click, a launch
//! while it already runs. On macOS they come to the running app as an Apple
//! event. Elsewhere they are a second launch's arguments, which that launch
//! passes to the copy already running before it ends (Electron's
//! single-instance lock and `second-instance`).

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui;
use serde_json::{json, Value};

/// What has come in and not been taken yet; the flag says to come forward.
static WAITING: Mutex<(Vec<PathBuf>, bool)> = Mutex::new((Vec::new(), false));
static CTX: OnceLock<egui::Context> = OnceLock::new();
/// Held for as long as this copy runs, and the file that says how to reach it.
static HELD: Mutex<Option<(File, PathBuf)>> = Mutex::new(None);

/// Repaint this when something arrives.
pub fn listen(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

/// The files that arrived since the last call, and whether to come forward.
pub fn take() -> (Vec<PathBuf>, bool) {
    std::mem::take(&mut *WAITING.lock().unwrap())
}

fn arrived(files: Vec<PathBuf>) {
    let mut w = WAITING.lock().unwrap();
    w.0.extend(files);
    w.1 = true;
    drop(w);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Be the one copy using `dir`, or pass `files` to the copy that is. False:
/// they were passed on, and this process should end.
pub fn claim(dir: &Path, files: &[PathBuf]) -> bool {
    let _ = std::fs::create_dir_all(dir);
    let Ok(lock) = File::options().create(true).truncate(false).write(true).open(dir.join("instance.lock")) else { return true };
    let note = dir.join("instance.json");
    // A copy that is just closing (an update restarting the app) lets go of
    // the lock within moments.
    for _ in 0..25 {
        if lock.try_lock().is_ok() {
            serve(&note);
            *HELD.lock().unwrap() = Some((lock, note));
            return true;
        }
        if pass_on(&note, files).is_some() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

/// This copy is closing: the next launch is its own.
pub fn release() {
    if let Some((lock, note)) = HELD.lock().unwrap().take() {
        let _ = std::fs::remove_file(note);
        let _ = lock.unlock();
    }
}

fn pass_on(note: &Path, files: &[PathBuf]) -> Option<()> {
    let v: Value = serde_json::from_slice(&std::fs::read(note).ok()?).ok()?;
    let port = u16::try_from(v["port"].as_u64()?).ok()?;
    let mut s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(1)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let files: Vec<String> = files.iter().map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone()).to_string_lossy().into_owned()).collect();
    writeln!(s, "{}", json!({ "token": v["token"], "files": files })).ok()?;
    let mut ok = [0; 2];
    s.read_exact(&mut ok).ok()?;
    (&ok == b"ok").then_some(())
}

fn serve(note: &Path) {
    let Ok(server) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else { return };
    let Ok(at) = server.local_addr() else { return };
    let token = cardmirror_core::flowdoc::new_id() + &cardmirror_core::flowdoc::new_id();
    let mut o = File::options();
    o.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    if o.open(note).and_then(|mut f| f.write_all(json!({ "port": at.port(), "token": token }).to_string().as_bytes())).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for s in server.incoming().flatten() {
            let _ = answer(s, &token);
        }
    });
}

fn answer(mut s: TcpStream, token: &str) -> Option<()> {
    s.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut line = Vec::new();
    let mut b = [0; 4096];
    while !line.ends_with(b"\n") && line.len() < 1 << 20 {
        match s.read(&mut b).ok()? {
            0 => break,
            n => line.extend_from_slice(&b[..n]),
        }
    }
    let v: Value = serde_json::from_slice(&line).ok()?;
    if v["token"] != token || HELD.lock().unwrap().is_none() {
        return None;
    }
    arrived(v["files"].as_array()?.iter().filter_map(|f| f.as_str().map(PathBuf::from)).collect());
    s.write_all(b"ok").ok()
}

/// `application:openURLs:`, which winit's app delegate doesn't have. It has
/// to be there before the app finishes launching: the file it was started
/// for arrives just before that.
#[cfg(target_os = "macos")]
pub mod mac {
    use std::path::PathBuf;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSArray, NSObject, NSString, NSURL};

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "CardMirrorLaunch"]
        struct Launch;

        impl Launch {
            #[unsafe(method(willFinishLaunching:))]
            fn will_finish(&self, _note: *mut AnyObject) {
                add_method();
            }
        }
    );

    extern "C-unwind" fn open_urls(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *const NSArray<NSURL>) {
        // SAFETY: AppKit passes an array of file URLs that outlives the call.
        let files: Vec<PathBuf> = unsafe { urls.as_ref() }.into_iter().flatten().filter_map(|u| Some(PathBuf::from(u.path()?.to_string()))).collect();
        super::arrived(files);
    }

    fn add_method() {
        let Some(m) = MainThreadMarker::new() else { return };
        let app = objc2_app_kit::NSApplication::sharedApplication(m);
        // SAFETY: the method has the signature AppKit calls it with (two
        // objects in, nothing out), and is added only if the class has none.
        // Setting the same delegate again makes AppKit notice it.
        unsafe {
            let delegate: *mut AnyObject = msg_send![&*app, delegate];
            let Some(d) = delegate.as_ref() else { return };
            let f: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *const NSArray<NSURL>) = open_urls;
            objc2::ffi::class_addMethod(d.class() as *const AnyClass as *mut AnyClass, sel!(application:openURLs:), std::mem::transmute::<_, Imp>(f), c"v@:@@".as_ptr());
            let _: () = msg_send![&*app, setDelegate: delegate];
        }
    }

    /// Call before the app starts.
    pub fn install() {
        let Some(m) = MainThreadMarker::new() else { return };
        // SAFETY: plain Foundation calls; the observer lives for the whole run.
        unsafe {
            let o: Retained<Launch> = msg_send![Launch::alloc(m), init];
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
            let _: () = msg_send![center, addObserver: &*o, selector: sel!(willFinishLaunching:), name: &*name, object: std::ptr::null::<AnyObject>()];
            std::mem::forget(o);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_passes_its_files_on() {
        let dir = std::env::temp_dir().join(format!("cm-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(claim(&dir, &[]));
        // As this system writes a whole path (Windows adds the drive).
        let files: Vec<PathBuf> = ["/x/1AC.docx", "/x/flow.xlsx"].iter().map(|f| std::path::absolute(f).unwrap()).collect();
        assert!(!claim(&dir, &files));
        assert_eq!(take(), (files, true));
        // A stranger without the token is turned away.
        let port = serde_json::from_slice::<Value>(&std::fs::read(dir.join("instance.json")).unwrap()).unwrap()["port"].as_u64().unwrap();
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port as u16)).unwrap();
        writeln!(s, "{}", json!({ "token": "no", "files": ["/etc/passwd"] })).unwrap();
        let mut b = Vec::new();
        let _ = s.read_to_end(&mut b);
        assert!(b.is_empty() && take().0.is_empty());
        release();
        assert!(claim(&dir, &[]), "the next launch is its own once the first has closed");
        release();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
