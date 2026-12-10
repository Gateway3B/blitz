//! What an Android `NativeActivity` leaves out, supplied by the app's activity
//! over JNI: where the system's bars and the keyboard cover the window, and a
//! view for the soft keyboard to type into.
//!
//! Winit reports no insets on Android and drops what a keyboard composes and
//! commits: a `NativeActivity` gives the keyboard no input connection, so only
//! key events reach the app and most keyboards type nothing at all. The
//! activity in `android/MainActivity.kt` (next to this crate's manifest; an app
//! uses it as its `MainActivity`) draws edge to edge, reports its insets, and
//! forwards its keyboard's edits here. An activity without it still runs, with
//! neither.

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use blitz_traits::events::BlitzImeEvent;
use blitz_traits::shell::TextInputKind;
use jni::objects::{GlobalRef, JObject, JString};
use jni::sys::jint;
use jni::{JNIEnv, JavaVM, NativeMethod};
use winit::dpi::PhysicalInsets;

use crate::event::{BlitzShellEvent, BlitzShellProxy};

/// Something the activity reported, delivered to every window on the event loop.
#[derive(Debug, Clone)]
pub enum AndroidEvent {
    /// The system's bars or the keyboard moved: the next redraw picks up the insets.
    InsetsChanged,
    /// The soft keyboard composed, committed or deleted text.
    Ime(BlitzImeEvent),
    /// The system's Back, from the back callback that Android 13 and later use in place
    /// of the Back key (always from Android 16).
    Back,
}

/// The system's bars and cutouts, in physical pixels, as the activity last reported them.
static SYSTEM_INSETS: Mutex<[u32; 4]> = Mutex::new([0; 4]);
/// How far the keyboard reaches up from the bottom of the window, in physical pixels.
static KEYBOARD_INSET: Mutex<u32> = Mutex::new(0);

struct Bridge {
    vm: JavaVM,
    activity: GlobalRef,
    proxy: BlitzShellProxy,
}

static BRIDGE: OnceLock<Option<Bridge>> = OnceLock::new();

/// The system's bars and cutouts, in physical pixels.
pub(crate) fn system_insets() -> PhysicalInsets<u32> {
    let [left, top, right, bottom] = *SYSTEM_INSETS.lock().unwrap();
    PhysicalInsets::new(top, left, bottom, right)
}

/// How far the soft keyboard reaches up from the bottom of the window, in physical pixels.
pub fn keyboard_inset() -> u32 {
    *KEYBOARD_INSET.lock().unwrap()
}

/// Connects to the activity: registers the methods it calls and tells it to start reporting.
/// Does nothing the second time, or if the activity has no bridge.
pub(crate) fn init(proxy: &BlitzShellProxy) {
    BRIDGE.get_or_init(|| {
        let bridge = connect(proxy.clone());
        if let Err(error) = &bridge {
            log(&format!(
                "blitz: the activity has no keyboard and insets bridge ({error}); \
                 see blitz-shell/android/MainActivity.kt"
            ));
        }
        bridge.ok()
    });
}

fn connect(proxy: BlitzShellProxy) -> jni::errors::Result<Bridge> {
    let app = crate::current_android_app();
    // SAFETY: the pointers are the process's VM and the activity, which outlive the app.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let mut env = vm.attach_current_thread_permanently()?;
    let class = env.get_object_class(&activity)?;
    let methods = [
        native("nativeInsets", "(IIIII)V", native_insets as *mut c_void),
        native(
            "nativeCommitText",
            "(Ljava/lang/String;)V",
            native_commit_text as *mut c_void,
        ),
        native(
            "nativeSetComposingText",
            "(Ljava/lang/String;I)V",
            native_set_composing_text as *mut c_void,
        ),
        native(
            "nativeDeleteSurrounding",
            "(II)V",
            native_delete_surrounding as *mut c_void,
        ),
        native("nativeBack", "()V", native_back as *mut c_void),
    ];
    if let Err(error) = env.register_native_methods(&class, &methods) {
        let _ = env.exception_clear();
        return Err(error);
    }
    let activity = env.new_global_ref(&activity)?;
    let bridge = Bridge {
        vm,
        activity,
        proxy,
    };
    call(&bridge, "blitzReady");
    Ok(bridge)
}

fn native(name: &str, sig: &str, fn_ptr: *mut c_void) -> NativeMethod {
    NativeMethod {
        name: name.into(),
        sig: sig.into(),
        fn_ptr,
    }
}

/// Calls a method of the activity that takes nothing, from the event loop's thread.
fn call(bridge: &Bridge, method: &str) {
    let Ok(mut env) = bridge.vm.attach_current_thread_permanently() else {
        return;
    };
    if env
        .call_method(bridge.activity.as_obj(), method, "()V", &[])
        .is_err()
    {
        let _ = env.exception_clear();
    }
}

/// Shows or hides the soft keyboard, the one that suits `kind`. A text field that takes
/// focus calls this; showing it again for another field starts a new edit, so the
/// keyboard's suggestions start over. A field that asks for none (`inputmode="none"`)
/// hides it. Returns whether the activity has the bridge (otherwise winit's own request
/// is the fallback, which shows a keyboard that sends key events only).
pub(crate) fn set_keyboard_visible(visible: bool, kind: TextInputKind) -> bool {
    let Some(Some(bridge)) = BRIDGE.get() else {
        return false;
    };
    if visible {
        set_input_kind(bridge, kind);
    }
    call(
        bridge,
        if visible && kind != TextInputKind::None {
            "blitzShowKeyboard"
        } else {
            "blitzHideKeyboard"
        },
    );
    true
}

/// Tell the activity which keyboard the next edit wants: the numbers of
/// `MainActivity.inputTypeFor`.
fn set_input_kind(bridge: &Bridge, kind: TextInputKind) {
    let code = match kind {
        TextInputKind::Text | TextInputKind::None => 0,
        TextInputKind::Search => 1,
        TextInputKind::Email => 2,
        TextInputKind::Url => 3,
        TextInputKind::Tel => 4,
        TextInputKind::Numeric => 5,
        TextInputKind::Decimal => 6,
        TextInputKind::Password => 7,
        TextInputKind::Multiline => 8,
    };
    let Ok(mut env) = bridge.vm.attach_current_thread_permanently() else {
        return;
    };
    if env
        .call_method(
            bridge.activity.as_obj(),
            "blitzSetInputKind",
            "(I)V",
            &[jni::objects::JValue::Int(code)],
        )
        .is_err()
    {
        let _ = env.exception_clear();
    }
}

/// Puts the app in the background, as Android does with a Back nothing handled.
pub(crate) fn leave() {
    if let Some(Some(bridge)) = BRIDGE.get() {
        call(bridge, "blitzLeave");
    }
}

fn send(event: AndroidEvent) {
    if let Some(Some(bridge)) = BRIDGE.get() {
        bridge.proxy.send_event(BlitzShellEvent::Android(event));
    }
}

fn string(env: &mut JNIEnv, text: &JString) -> String {
    env.get_string(text).map(Into::into).unwrap_or_default()
}

fn count(value: jint) -> u32 {
    value.max(0) as u32
}

// The activity calls these on its UI thread.

extern "system" fn native_insets(
    _env: JNIEnv,
    _activity: JObject,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    keyboard: jint,
) {
    let insets = [count(left), count(top), count(right), count(bottom)];
    let changed = {
        let mut system = SYSTEM_INSETS.lock().unwrap();
        let mut keyboard_inset = KEYBOARD_INSET.lock().unwrap();
        let changed = *system != insets || *keyboard_inset != count(keyboard);
        *system = insets;
        *keyboard_inset = count(keyboard);
        changed
    };
    if changed {
        send(AndroidEvent::InsetsChanged);
    }
}

extern "system" fn native_commit_text(mut env: JNIEnv, _activity: JObject, text: JString) {
    let text = string(&mut env, &text);
    send(AndroidEvent::Ime(BlitzImeEvent::Commit(text)));
}

extern "system" fn native_set_composing_text(
    mut env: JNIEnv,
    _activity: JObject,
    text: JString,
    cursor_bytes: jint,
) {
    let text = string(&mut env, &text);
    let cursor = (count(cursor_bytes) as usize).min(text.len());
    send(AndroidEvent::Ime(BlitzImeEvent::Preedit(
        text,
        Some((cursor, cursor)),
    )));
}

extern "system" fn native_delete_surrounding(
    _env: JNIEnv,
    _activity: JObject,
    before_bytes: jint,
    after_bytes: jint,
) {
    send(AndroidEvent::Ime(BlitzImeEvent::DeleteSurrounding {
        before_bytes: count(before_bytes) as usize,
        after_bytes: count(after_bytes) as usize,
    }));
}

extern "system" fn native_back(_env: JNIEnv, _activity: JObject) {
    send(AndroidEvent::Back);
}

/// Writes to logcat, where stderr does not go unless the app redirects it.
fn log(message: &str) {
    eprintln!("{message}");
}

/// Asks Android for the display's high refresh rate while the page moves, and gives
/// it back once the page is still.
///
/// Phones with an adaptive display (120 Hz, dropping to 60 or lower when nothing
/// moves) run an app at the low rate unless it asks for more. A browser asks while it
/// scrolls or animates; a `NativeActivity` drawing its own surface asks for nothing,
/// so Blitz scrolled at 60 fps on a 120 Hz phone where the web view scrolled at 120
/// (measured on a OnePlus 12 class phone, 2026-12-09). The request is the surface's
/// own frame rate (`ANativeWindow_setFrameRate`, Android 11 and later, looked up at
/// run time so older Androids still start), which the system weighs against its
/// other votes; it is cleared after [`FrameRateVote::IDLE`] without motion, so a
/// still page does not keep the display at full rate.
pub struct FrameRateVote {
    /// The surface the high rate was asked for on, if it is asked for: a surface the
    /// activity replaced (after a pause) carries no vote.
    voted_on: Option<usize>,
    last_frame: Option<std::time::Instant>,
    /// When motion was last seen: frames close together, not a lone repaint (a caret's
    /// blink or a clock's tick would otherwise hold the display at full rate).
    last_motion: Option<std::time::Instant>,
    idle_check_pending: bool,
}

impl FrameRateVote {
    /// The rate asked for. The system picks the nearest rate the display has (90 on a
    /// 90 Hz phone); a 60 Hz display is unaffected.
    const HIGH: f32 = 120.0;
    /// Two frames drawn within this are motion.
    const MOTION_GAP: std::time::Duration = std::time::Duration::from_millis(60);
    /// How long without motion before the request is cleared.
    pub const IDLE: std::time::Duration = std::time::Duration::from_millis(1000);

    pub const fn new() -> Self {
        Self {
            voted_on: None,
            last_frame: None,
            last_motion: None,
            idle_check_pending: false,
        }
    }

    /// A frame was drawn (or a touch began, which `motion` marks as motion whatever
    /// the frames do): asks for the high rate if the page is moving.
    pub fn frame_drawn(
        &mut self,
        window: &dyn winit::window::Window,
        proxy: &BlitzShellProxy,
        motion: bool,
    ) {
        let now = std::time::Instant::now();
        let close = self
            .last_frame
            .is_some_and(|last| now.duration_since(last) <= Self::MOTION_GAP);
        self.last_frame = Some(now);
        if !(motion || close) {
            return;
        }
        self.last_motion = Some(now);
        let Some(surface) = native_window(window) else {
            return;
        };
        if self.voted_on != Some(surface as usize) && set_frame_rate(surface, Self::HIGH) {
            self.voted_on = Some(surface as usize);
        }
        if self.voted_on.is_some() && !self.idle_check_pending {
            self.idle_check_pending = true;
            schedule_idle_check(proxy, window.id(), Self::IDLE);
        }
    }

    /// The idle check came due: clears the request if nothing moved since, or checks
    /// again when the motion that held it will have been still for [`Self::IDLE`].
    pub fn idle_check(&mut self, window: &dyn winit::window::Window, proxy: &BlitzShellProxy) {
        self.idle_check_pending = false;
        let Some(voted_on) = self.voted_on else {
            return;
        };
        let still_for = self.last_motion.map_or(Self::IDLE, |last| last.elapsed());
        if still_for < Self::IDLE {
            self.idle_check_pending = true;
            schedule_idle_check(proxy, window.id(), Self::IDLE - still_for);
            return;
        }
        self.voted_on = None;
        // Cleared only on the surface the vote was made on: a replaced surface carries
        // none.
        if native_window(window).map(|surface| surface as usize) == Some(voted_on) {
            set_frame_rate(voted_on as *mut c_void, 0.0);
        }
    }
}

fn schedule_idle_check(
    proxy: &BlitzShellProxy,
    window_id: winit::window::WindowId,
    after: std::time::Duration,
) {
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(after);
        proxy.send_event(BlitzShellEvent::FrameRateIdle { window_id });
    });
}

/// The window's `ANativeWindow`, while it has a surface.
fn native_window(window: &dyn winit::window::Window) -> Option<*mut c_void> {
    use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::AndroidNdk(handle) => Some(handle.a_native_window.as_ptr()),
        _ => None,
    }
}

/// `ANativeWindow_setFrameRate(surface, rate, ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT)`;
/// a rate of 0 clears the request. False where Android has no such call (before 11) or
/// it failed.
fn set_frame_rate(surface: *mut c_void, rate: f32) -> bool {
    type SetFrameRate = unsafe extern "C" fn(*mut c_void, f32, i8) -> i32;
    unsafe extern "C" {
        fn dlopen(filename: *const std::ffi::c_char, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }
    static FUNCTION: OnceLock<Option<SetFrameRate>> = OnceLock::new();
    let function = FUNCTION.get_or_init(|| {
        const RTLD_NOW: i32 = 2;
        // SAFETY: libandroid is the system library every NativeActivity app links, and
        // the symbol, where it exists, has exactly this signature (android/native_window.h).
        unsafe {
            let library = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
            if library.is_null() {
                return None;
            }
            let symbol = dlsym(library, c"ANativeWindow_setFrameRate".as_ptr());
            (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, SetFrameRate>(symbol))
        }
    });
    let Some(function) = function else {
        return false;
    };
    // SAFETY: `surface` is the window's live ANativeWindow, from winit on the event
    // loop's thread.
    unsafe { function(surface, rate, 0) == 0 }
}
