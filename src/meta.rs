//! macOS ImageIO, PDFKit and Spotlight metadata bindings. No helper processes.
use objc2::{
    class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_foundation::NSString;
use std::{collections::HashMap, ffi::c_void, ptr::null};
pub type Props = HashMap<String, String>;
type Ref = *const c_void;
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(alloc: Ref, bytes: *const u8, n: isize, is_dir: u8) -> Ref;
    fn CFStringCreateWithBytes(alloc: Ref, ptr: *const u8, n: isize, encoding: u32, ext: u8) -> Ref;
    fn CFStringGetCString(s: Ref, buf: *mut u8, n: isize, encoding: u32) -> u8;
    fn CFDictionaryGetValue(d: Ref, k: Ref) -> Ref;
    fn CFRelease(obj: Ref);
    fn CFCopyDescription(obj: Ref) -> Ref;
    fn CFGetTypeID(obj: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(value: Ref, kind: isize, target: *mut c_void) -> u8;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(value: Ref) -> isize;
    fn CFArrayGetValueAtIndex(value: Ref, index: isize) -> Ref;
}
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithURL(url: Ref, opts: Ref) -> Ref;
    fn CGImageSourceCopyPropertiesAtIndex(src: Ref, i: usize, opts: Ref) -> Ref;
    static kCGImagePropertyPixelWidth: Ref;
    static kCGImagePropertyPixelHeight: Ref;
    static kCGImagePropertyDepth: Ref;
    static kCGImagePropertyOrientation: Ref;
}
#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn MDItemCreateWithURL(alloc: Ref, url: Ref) -> Ref;
    fn MDItemCopyAttribute(item: Ref, attr: Ref) -> Ref;
}
#[link(name = "PDFKit", kind = "framework")]
unsafe extern "C" {}
struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}
unsafe fn text(p: Ref) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let kind = unsafe { CFGetTypeID(p) };
    if kind == unsafe { CFNumberGetTypeID() } {
        let mut v = 0f64;
        // kCFNumberFloat64Type. A CoreFoundation object's description
        // can include type names, addresses and punctuation.
        return (unsafe { CFNumberGetValue(p, 6, (&raw mut v).cast()) } != 0 && v.is_finite()).then(|| v.to_string());
    }
    if kind == unsafe { CFArrayGetTypeID() } {
        let tags = (0..unsafe { CFArrayGetCount(p) }.min(512))
            .filter_map(|i| {
                let item = unsafe { CFArrayGetValueAtIndex(p, i) };
                if !item.is_null() && unsafe { CFGetTypeID(item) == CFStringGetTypeID() } {
                    unsafe { text(item) }
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        return Some(tags.join(", "));
    }
    let desc;
    let s = if kind == unsafe { CFStringGetTypeID() } {
        p
    } else {
        desc = Owned(unsafe { CFCopyDescription(p) });
        desc.0
    };
    let mut b = [0; 4096];
    if s.is_null() || unsafe { CFStringGetCString(s, b.as_mut_ptr(), b.len() as isize, 0x08000100) } == 0 {
        return None;
    }
    String::from_utf8(b[..b.iter().position(|c| *c == 0)?].into()).ok()
}
pub fn read(path: &str, image_properties: bool) -> Props {
    let mut out = Props::new();
    if !crate::allowed(std::path::Path::new(path)) || !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return out;
    }
    unsafe {
        let url = Owned(CFURLCreateFromFileSystemRepresentation(null(), path.as_ptr(), path.len() as isize, 0));
        if url.0.is_null() {
            return out;
        }
        if image_properties
            && matches!(
                crate::catalog::ext(path).to_ascii_lowercase().as_str(),
                "png"
                    | "jpg"
                    | "jpeg"
                    | "heic"
                    | "webp"
                    | "tif"
                    | "tiff"
                    | "gif"
                    | "bmp"
                    | "avif"
                    | "icns"
                    | "dng"
                    | "ico"
                    | "heif"
                    | "psd"
                    | "jxl"
                    | "raw"
            )
        {
            let src = Owned(CGImageSourceCreateWithURL(url.0, null()));
            if !src.0.is_null() {
                let props = Owned(CGImageSourceCopyPropertiesAtIndex(src.0, 0, null()));
                if !props.0.is_null() {
                    for (name, key) in [
                        ("width", kCGImagePropertyPixelWidth),
                        ("height", kCGImagePropertyPixelHeight),
                        ("bitdepth", kCGImagePropertyDepth),
                        ("orientation", kCGImagePropertyOrientation),
                    ] {
                        if let Some(v) = text(CFDictionaryGetValue(props.0, key)) {
                            out.insert(name.into(), v);
                        }
                    }
                }
            }
            if out.contains_key("width") {
                return out;
            }
        }
        let item = Owned(MDItemCreateWithURL(null(), url.0));
        if item.0.is_null() {
            return out;
        }
        for (key, attr) in [
            ("title", "kMDItemTitle"),
            ("album", "kMDItemAlbum"),
            ("artist", "kMDItemAuthors"),
            ("comment", "kMDItemComment"),
            ("genre", "kMDItemMusicalGenre"),
            ("year", "kMDItemRecordingYear"),
            ("track", "kMDItemAudioTrackNumber"),
            ("width", "kMDItemPixelWidth"),
            ("height", "kMDItemPixelHeight"),
            ("bitdepth", "kMDItemBitsPerSample"),
            ("tag", "kMDItemUserTags"),
            ("type", "kMDItemKind"),
            ("duration", "kMDItemDurationSeconds"),
        ] {
            if image_properties != matches!(key, "width" | "height" | "bitdepth") {
                continue;
            }
            let k = Owned(CFStringCreateWithBytes(null(), attr.as_ptr(), attr.len() as isize, 0x08000100, 0));
            if k.0.is_null() {
                continue;
            }
            let v = Owned(MDItemCopyAttribute(item.0, k.0));
            if let Some(t) = text(v.0) {
                out.insert(key.into(), t);
            }
        }
    }
    out
}
pub fn pdf(path: &str) -> Option<String> {
    autoreleasepool(|_| unsafe {
        let url: Retained<AnyObject> = msg_send![class!(NSURL),fileURLWithPath:&*NSString::from_str(path)];
        let doc: objc2::rc::Allocated<AnyObject> = msg_send![class!(PDFDocument), alloc];
        let doc: Option<Retained<AnyObject>> = msg_send![doc,initWithURL:&*url];
        let s: Option<Retained<NSString>> = msg_send![&*doc?, string];
        s.map(|v| v.to_string())
    })
}
