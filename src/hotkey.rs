//! A single, opt-in Carbon hot key. No input monitoring or event tap.
use all_locale::tr;
use std::{ffi::c_void, ptr::null_mut};
type Handle = *mut c_void;
#[derive(Clone, Copy, PartialEq, Default)]
#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}
#[repr(C)]
struct EventKind {
    class: u32,
    kind: u32,
}
const ID: HotKeyId = HotKeyId { signature: u32::from_be_bytes(*b"AllS"), id: 1 };
const PRESS: EventKind = EventKind { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
const PASS: i32 = -9874;
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Handle;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: HotKeyId,
        target: Handle,
        flags: u32,
        out: *mut Handle,
    ) -> i32;
    fn UnregisterEventHotKey(key: Handle) -> i32;
    fn InstallEventHandler(
        target: Handle,
        handler: extern "C" fn(Handle, Handle, Handle) -> i32,
        count: usize,
        types: *const EventKind,
        data: Handle,
        out: *mut Handle,
    ) -> i32;
    fn RemoveEventHandler(handler: Handle) -> i32;
    fn GetEventParameter(
        event: Handle,
        name: u32,
        kind: u32,
        actual: *mut u32,
        size: usize,
        written: *mut usize,
        out: Handle,
    ) -> i32;
}
extern "C" fn pressed(_: Handle, event: Handle, _: Handle) -> i32 {
    let mut key = HotKeyId::default();
    let ok = unsafe {
        GetEventParameter(
            event,
            u32::from_be_bytes(*b"----"),
            u32::from_be_bytes(*b"hkid"),
            null_mut(),
            std::mem::size_of::<HotKeyId>(),
            null_mut(),
            (&raw mut key).cast(),
        )
    };
    if ok != 0 || key != ID {
        return PASS;
    }
    crate::ui::raise_from_shortcut();
    0
}
pub struct Registration {
    key: Handle,
    handler: Handle,
}
impl Registration {
    pub fn register() -> Result<Self, String> {
        unsafe {
            let target = GetApplicationEventTarget();
            let (mut key, mut handler) = (null_mut(), null_mut());
            let status = RegisterEventHotKey(0x31, (1 << 11) | (1 << 12), ID, target, 0, &mut key);
            if status != 0 || key.is_null() {
                return Err(tr!(HotkeyConflict, status));
            }
            let status = InstallEventHandler(target, pressed, 1, &PRESS, null_mut(), &mut handler);
            if status != 0 || handler.is_null() {
                UnregisterEventHotKey(key);
                return Err(tr!(HotkeyFailed, status));
            }
            Ok(Self { key, handler })
        }
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            UnregisterEventHotKey(self.key);
            RemoveEventHandler(self.handler);
        }
    }
}
