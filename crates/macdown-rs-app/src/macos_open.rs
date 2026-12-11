//! Finder integration: a double-clicked document or an `x-macdown://` link
//! reaches a macOS app as an Apple Event, not as a command-line argument,
//! and winit doesn't surface those. This registers handlers for them and
//! turns each into an [`OpenRequest`] on the app's request channel.

use macdown_core::openreq::OpenRequest;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::runtime::{AnyClass, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSObject, NSString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::sync::mpsc::Sender;

const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const CORE_SUITE: u32 = four(b"aevt");
const OPEN_DOCUMENTS: u32 = four(b"odoc");
const INTERNET_SUITE: u32 = four(b"GURL");
const GET_URL: u32 = four(b"GURL");
const DIRECT_OBJECT: u32 = four(b"----");

/// Where open requests go. Global because the Objective-C callbacks below
/// are plain functions with nowhere else to keep state.
struct Sink {
    tx: Mutex<Sender<OpenRequest>>,
    /// Set once the window exists; requests that arrive earlier just wait in
    /// the channel until the first frame.
    ctx: OnceLock<eframe::egui::Context>,
}

static SINK: OnceLock<Sink> = OnceLock::new();

fn submit(reqs: impl IntoIterator<Item = OpenRequest>) {
    let Some(sink) = SINK.get() else { return };
    let mut any = false;
    if let Ok(tx) = sink.tx.lock() {
        for r in reqs {
            any |= tx.send(r).is_ok();
        }
    }
    if let (true, Some(ctx)) = (any, sink.ctx.get()) {
        ctx.request_repaint();
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacDownOpenHandler"]
    struct OpenHandler;

    impl OpenHandler {
        #[unsafe(method(handleEvent:withReplyEvent:))]
        fn handle_event(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            submit(strings(event).iter().filter_map(|s| request_from(s)));
        }

        #[unsafe(method(appWillFinishLaunching:))]
        fn app_will_finish_launching(&self, _note: &AnyObject) {
            register(self);
        }
    }
);

/// The strings in the event's direct object: a list of file URLs for an
/// open-documents event, a single URL for a get-URL event.
fn strings(event: &NSAppleEventDescriptor) -> Vec<String> {
    let Some(obj) = event.paramDescriptorForKeyword(DIRECT_OBJECT) else { return Vec::new() };
    let n = obj.numberOfItems();
    if n == 0 {
        return obj.stringValue().map(|s| s.to_string()).into_iter().collect();
    }
    (1..=n) // Apple Event lists are 1-based
        .filter_map(|i| obj.descriptorAtIndex(i))
        .filter_map(|d| d.stringValue())
        .map(|s| s.to_string())
        .collect()
}

/// A `file://` URL (Finder) or an `x-macdown://` URL.
fn request_from(s: &str) -> Option<OpenRequest> {
    if s.starts_with("file:") {
        let url = url::Url::parse(s).ok()?;
        return Some(OpenRequest::file(url.to_file_path().ok()?));
    }
    OpenRequest::from_url(s)
}

/// `-application:openURLs:` for the app delegate. With document types in
/// `Info.plist`, AppKit routes Finder's open event to the delegate when it
/// answers this, and otherwise to NSDocumentController, which shows an
/// "can't open" alert because this app has no NSDocument classes.
extern "C-unwind" fn open_urls(_this: &AnyObject, _cmd: Sel, _app: &AnyObject, urls: &AnyObject) {
    let n: usize = unsafe { msg_send![urls, count] };
    let reqs: Vec<OpenRequest> = (0..n)
        .filter_map(|i| {
            let url: &AnyObject = unsafe { msg_send![urls, objectAtIndex: i] };
            let s: Option<Retained<NSString>> = unsafe { msg_send![url, absoluteString] };
            request_from(&s?.to_string())
        })
        .collect();
    submit(reqs);
}

/// Whether the document has unsaved changes; kept current by the app.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// Set when Cmd+Q (or Dock ▸ Quit) was refused because of unsaved changes.
static QUIT_ASKED: AtomicBool = AtomicBool::new(false);

pub fn set_dirty(dirty: bool) {
    DIRTY.store(dirty, Ordering::Relaxed);
}

/// `true` once per refused quit; the app should then run its usual close
/// flow, which asks about saving.
pub fn take_quit_request() -> bool {
    QUIT_ASKED.swap(false, Ordering::Relaxed)
}

/// `-applicationShouldTerminate:`. The default Quit item calls
/// `[NSApp terminate:]`, which would exit without the window ever seeing a
/// close request, so unsaved changes would be lost. With changes, refuse and
/// let the app ask; otherwise quit as usual.
extern "C-unwind" fn should_terminate(_this: &AnyObject, _cmd: Sel, _app: &AnyObject) -> usize {
    const TERMINATE_CANCEL: usize = 0;
    const TERMINATE_NOW: usize = 1;
    if !DIRTY.load(Ordering::Relaxed) {
        return TERMINATE_NOW;
    }
    QUIT_ASKED.store(true, Ordering::Relaxed);
    if let Some(ctx) = SINK.get().and_then(|s| s.ctx.get()) {
        ctx.request_repaint();
    }
    TERMINATE_CANCEL
}

/// Hooks Finder's open event and `x-macdown://` links. Runs when AppKit is
/// about to finish launching: after winit has set its app delegate, and
/// before AppKit delivers the launch-time open event.
fn register(handler: &OpenHandler) {
    // Finder's open event: have the delegate take it (see `open_urls`).
    let app: Retained<AnyObject> = unsafe { msg_send![AnyClass::get(c"NSApplication").unwrap(), sharedApplication] };
    let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*app, delegate] };
    if let Some(d) = delegate {
        let cls = d.class() as *const AnyClass as *mut AnyClass;
        let imp: objc2::runtime::Imp = unsafe {
            std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &AnyObject), unsafe extern "C-unwind" fn()>(open_urls)
        };
        let term: objc2::runtime::Imp = unsafe {
            std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> usize, unsafe extern "C-unwind" fn()>(should_terminate)
        };
        unsafe {
            objc2::ffi::class_addMethod(cls, sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
            objc2::ffi::class_addMethod(cls, sel!(applicationShouldTerminate:), term, c"Q@:@".as_ptr());
        }
    }

    // x-macdown:// links, and open events that reach the manager directly.
    let manager = NSAppleEventManager::sharedAppleEventManager();
    let sel = sel!(handleEvent:withReplyEvent:);
    let target: &AnyObject = handler;
    for (class, id) in [(CORE_SUITE, OPEN_DOCUMENTS), (INTERNET_SUITE, GET_URL)] {
        unsafe {
            let _: () = msg_send![&*manager, setEventHandler: target, andSelector: sel, forEventClass: class, andEventID: id];
        }
    }
}

/// Call on the main thread before the event loop starts. Requests arrive on
/// `tx` for the rest of the process.
pub fn install(tx: Sender<OpenRequest>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if SINK.set(Sink { tx: Mutex::new(tx), ctx: OnceLock::new() }).is_err() {
        return;
    }
    let handler: Retained<OpenHandler> = unsafe { msg_send![mtm.alloc::<OpenHandler>(), init] };
    let center: Retained<AnyObject> = unsafe { msg_send![AnyClass::get(c"NSNotificationCenter").unwrap(), defaultCenter] };
    let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
    let none: *const AnyObject = std::ptr::null();
    unsafe {
        let _: () = msg_send![&*center, addObserver: &*handler, selector: sel!(appWillFinishLaunching:), name: &*name, object: none];
    }
    // Neither the notification centre nor the event manager retains it.
    std::mem::forget(handler);
}

/// Lets later requests wake the UI.
pub fn set_context(ctx: eframe::egui::Context) {
    if let Some(sink) = SINK.get() {
        let _ = sink.ctx.set(ctx);
    }
}
