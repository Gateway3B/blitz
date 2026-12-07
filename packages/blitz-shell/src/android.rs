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
