//! macOS: files opened from Finder (a double-click, "Open With", or dropping onto the Dock
//! icon) arrive as an `application:openURLs:` message to the application delegate, not on the
//! command line; and Cmd+Q, or Quit in the menu or the Dock, ends the program without closing
//! its window first. winit's delegate handles neither, so both are added to its class here,
//! through the Objective-C runtime, after the event loop exists and before it starts: in time
//! for the files that launch the app.

use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

type Id = *mut c_void;
type Sel = *const c_void;
type Class = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn class_addMethod(cls: Class, name: Sel, imp: *const c_void, types: *const c_char) -> u8;
    fn objc_msgSend();
}

static FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CTX: OnceLock<egui::Context> = OnceLock::new();
static UNSAVED: AtomicBool = AtomicBool::new(false);

pub fn set_context(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

/// The files Finder sent since the last call.
pub fn take_files() -> Vec<PathBuf> {
    std::mem::take(&mut *FILES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// With unsaved changes, quitting closes the window instead, which asks about them.
pub fn set_unsaved(on: bool) {
    UNSAVED.store(on, Ordering::Relaxed);
}

/// `-[NSArray count]`
unsafe fn count(array: Id) -> usize {
    let send: unsafe extern "C" fn(Id, Sel) -> usize = unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { send(array, sel_registerName(c"count".as_ptr())) }
}

/// `-[NSArray objectAtIndex:]`
unsafe fn object_at(array: Id, i: usize) -> Id {
    let send: unsafe extern "C" fn(Id, Sel, usize) -> Id = unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { send(array, sel_registerName(c"objectAtIndex:".as_ptr()), i) }
}

/// `-[NSURL fileSystemRepresentation]`: the path as a C string, or null for a non-file URL.
unsafe fn file_path(url: Id) -> Option<PathBuf> {
    let send: unsafe extern "C" fn(Id, Sel) -> *const c_char = unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    let p = unsafe { send(url, sel_registerName(c"fileSystemRepresentation".as_ptr())) };
    if p.is_null() {
        return None;
    }
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(unsafe { CStr::from_ptr(p) }.to_bytes())))
}

/// `- (void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls`
unsafe extern "C" fn open_urls(_this: Id, _cmd: Sel, _app: Id, urls: Id) {
    if urls.is_null() {
        return;
    }
    for i in 0..unsafe { count(urls) } {
        if let Some(path) = unsafe { file_path(object_at(urls, i)) } {
            FILES.lock().unwrap_or_else(|e| e.into_inner()).push(path);
        }
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// `- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender`
unsafe extern "C" fn should_terminate(_this: Id, _cmd: Sel, _app: Id) -> usize {
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    match CTX.get() {
        Some(ctx) if UNSAVED.load(Ordering::Relaxed) => {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx.request_repaint();
            CANCEL
        }
        _ => NOW,
    }
}

/// Adds the handlers to winit's application delegate. Call after the event loop is built.
pub fn add_handlers() {
    unsafe {
        let cls = objc_getClass(c"WinitApplicationDelegate".as_ptr());
        if cls.is_null() {
            eprintln!("RhubarbHMI Studio: winit's application delegate was not found; files opened from Finder are ignored, and quitting does not ask about unsaved changes");
            return;
        }
        // v@:@@ = returns void; self, _cmd, two objects
        class_addMethod(cls, sel_registerName(c"application:openURLs:".as_ptr()), open_urls as *const c_void, c"v@:@@".as_ptr());
        // Q@:@ = returns NSUInteger; self, _cmd, one object
        class_addMethod(cls, sel_registerName(c"applicationShouldTerminate:".as_ptr()), should_terminate as *const c_void, c"Q@:@".as_ptr());
    }
}

/// Takes the Services submenu out of winit's menu. macOS fills it at the first key press after
/// the start and asks the Shortcuts app for that, which froze Studio for 3 seconds on GitHub's
/// Intel Mac; and Studio has nothing to offer to a service. Call once the app has launched.
pub fn remove_services() {
    unsafe {
        let msg = objc_msgSend as *const c_void;
        let get: unsafe extern "C" fn(Id, Sel) -> Id = std::mem::transmute(msg);
        let index_of: unsafe extern "C" fn(Id, Sel, Id) -> isize = std::mem::transmute(msg);
        let remove: unsafe extern "C" fn(Id, Sel, isize) = std::mem::transmute(msg);
        let set: unsafe extern "C" fn(Id, Sel, Id) = std::mem::transmute(msg);
        let app = get(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
        let services = get(app, sel_registerName(c"servicesMenu".as_ptr()));
        // The menu it is in. A message to nil does nothing and returns nil.
        let menu = get(services, sel_registerName(c"supermenu".as_ptr()));
        if menu.is_null() {
            return;
        }
        let i = index_of(menu, sel_registerName(c"indexOfItemWithSubmenu:".as_ptr()), services);
        set(app, sel_registerName(c"setServicesMenu:".as_ptr()), std::ptr::null_mut());
        if i >= 0 {
            remove(menu, sel_registerName(c"removeItemAtIndex:".as_ptr()), i);
        }
    }
}

/// Apps started from Finder don't get the shell's PATH, so Python from Homebrew or python.org
/// would not be found for the preview's scripts. Call before any thread starts.
pub fn add_python_paths() {
    let old = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into());
    let extra = ["/opt/homebrew/bin", "/usr/local/bin", "/Library/Frameworks/Python.framework/Versions/Current/bin"];
    let mut all: Vec<&str> = old.split(':').collect();
    let missing: Vec<&str> = extra.into_iter().filter(|e| !all.contains(e)).collect();
    // Before /usr/bin, whose python3 may only offer to install developer tools
    let at = all.iter().position(|p| *p == "/usr/bin").unwrap_or(all.len());
    all.splice(at..at, missing);
    // SAFETY: no other thread runs yet.
    unsafe { std::env::set_var("PATH", all.join(":")) };
}
