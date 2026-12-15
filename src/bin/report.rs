//! Capture synthetic measurements in a native AppKit view using the
//! verify JSON, an archive test or a saved replay. No screen recording.
#![allow(unsafe_op_in_unsafe_fn)]
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained},
    runtime::AnyObject as Obj,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
type Id = Retained<Obj>;
macro_rules! send {($($t:tt)*)=>{{let _:()=msg_send![$($t)*];}}}
macro_rules! obj {($($t:tt)*)=>{{let x:Id=msg_send![$($t)*];x}}}
mod archive;
mod film;
mod sweep;
const INK: u32 = 0x122e36;
const BLUE: u32 = 0x086c74;
const MUTED: u32 = 0x48626a;
const RULE: u32 = 0xdce7e9;
fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}
unsafe fn color(rgb: u32) -> Id {
    let r = ((rgb >> 16) & 255) as f64 / 255.;
    let g = ((rgb >> 8) & 255) as f64 / 255.;
    let b = (rgb & 255) as f64 / 255.;
    obj![class!(NSColor),colorWithSRGBRed:r,green:g,blue:b,alpha:1.0f64]
}
fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
struct View {
    window: Id,
    root: Id,
    w: f64,
    h: f64,
}
impl View {
    unsafe fn new(w: f64, h: f64, bg: u32) -> Self {
        let a: Allocated<Obj> = msg_send![class!(NSWindow), alloc];
        let window = obj![a,initWithContentRect:frame(0.,0.,w,h),styleMask:0usize,backing:2usize,defer:false];
        send![&*window,setReleasedWhenClosed:false];
        send![&*window,setIgnoresMouseEvents:true];
        send![&*window,setAlphaValue:0.0f64];
        let root = obj![&*window, contentView];
        let view = Self { root, window, w, h };
        view.bar(0., 0., w, h, bg);
        view
    }
    unsafe fn bar(&self, x: f64, y: f64, w: f64, h: f64, fill: u32) {
        let a: Allocated<Obj> = msg_send![class!(NSBox), alloc];
        let b = obj![a,initWithFrame:frame(x,self.h-y-h,w,h)];
        send![&*b,setBoxType:4usize];
        send![&*b,setBorderType:0usize];
        send![&*b,setTitlePosition:0usize];
        send![&*b,setBorderWidth:0.0f64];
        send![&*b,setTransparent:false];
        send![&*b,setFillColor:&*color(fill)];
        send![&*self.root,addSubview:&*b]
    }
    unsafe fn icon(&self, x: f64, y: f64, size: f64, path: &Path) {
        let a: Allocated<Obj> = msg_send![class!(NSImage), alloc];
        let pic = obj![a,initWithContentsOfFile:&*ns(&path.to_string_lossy())];
        let v = obj![class!(NSImageView),imageViewWithImage:&*pic];
        send![&*v,setImageScaling:3usize];
        send![&*v,setFrame:frame(x,self.h-y-size,size,size)];
        send![&*self.root,addSubview:&*v]
    }
    /// Positive x is the leading edge, negative x is a trailing edge.
    unsafe fn text(&self, x: f64, y: f64, size: f64, weight: f64, rgb: u32, s: &str) {
        let v = obj![class!(NSTextField),labelWithString:&*ns(s)];
        let font = obj![class!(NSFont),systemFontOfSize:size,weight:weight];
        send![&*v,setFont:&*font];
        send![&*v,setTextColor:&*color(rgb)];
        let fit: NSSize = msg_send![&*v, fittingSize];
        let w = fit.width.ceil() + 6.;
        let h = fit.height.ceil();
        let pos = if x >= 0. { x - 2. } else { -x - w + 2. };
        if x < 0. {
            send![&*v,setAlignment:2isize];
        }
        assert!(pos >= 0. && pos + w <= self.w, "label does not fit {s} {pos} {w}");
        send![&*v,setFrame:frame(pos,self.h-y-h,w,h)];
        send![&*self.root,addSubview:&*v]
    }
    unsafe fn capture(&self, path: &Path) {
        send![&*self.window,orderWindow:-1isize,relativeTo:0isize];
        let root = &*self.root;
        send![root, layoutSubtreeIfNeeded];
        send![root, displayIfNeeded];
        let b = frame(0., 0., self.w, self.h);
        let bitmap = obj![root,bitmapImageRepForCachingDisplayInRect:b];
        send![root,cacheDisplayInRect:b,toBitmapImageRep:&*bitmap];
        let props = obj![class!(NSDictionary), dictionary];
        let png = obj![&*bitmap,representationUsingType:4usize,properties:&*props];
        let ok: bool = msg_send![&*png,writeToFile:&*ns(&path.to_string_lossy()),atomically:true];
        assert!(ok);
        let nil: *mut Obj = std::ptr::null_mut();
        send![&*self.window,orderOut:nil];
    }
}
fn count(n: u64) -> String {
    let mut s = n.to_string();
    let mut i = s.len();
    while i > 3 {
        i -= 3;
        s.insert(i, ',')
    }
    s
}
fn value(row: &Value, key: &str) -> u64 {
    row[key].as_u64().expect("missing integer in report")
}
fn ms(ns: u64) -> String {
    format!("{:.3} ms", ns as f64 / 1e6)
}
fn confirm(row: &Value, n: usize) {
    let mut data: Vec<u64> = row["ns"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
    assert_eq!(data.len(), n);
    data.sort_unstable();
    for (label, p) in [("p50_ns", 50), ("p95_ns", 95)] {
        assert_eq!(value(row, label), data[(n * p).div_ceil(100) - 1])
    }
}
unsafe fn report(d: &Value, dir: &Path) {
    let first = &d["distinct"];
    let repeats = d["repeated"].as_array().unwrap();
    assert_eq!(repeats.len(), 5);
    assert_eq!(value(first, "hits_per_query"), 1);
    confirm(first, 101);
    let view = View::new(928., 632., 0xffffff);
    view.bar(0., 0., 928., 151., 0xe8f7f5);
    view.icon(22., 19., 112., &dir.join("All.png"));
    view.text(148., 28., 16., 0.36, BLUE, &format!("ALL   {}      /      SEARCH BENCHMARK", env!("CARGO_PKG_VERSION")));
    view.text(146., 52., 39., 0.48, INK, &format!("{} synthetic files", count(value(d, "files"))));
    view.text(
        148.,
        105.,
        16.,
        0.,
        MUTED,
        &format!(
            "{} folders    ·    Prepared in-memory index    ·    {} different filenames tested",
            count(value(d, "directories")),
            first["ns"].as_array().unwrap().len()
        ),
    );
    for (x, label) in [(40., "Query"), (-520., "Runs"), (-637., "Hits per run"), (-760., "Median"), (-886., "P95")] {
        view.text(x, 169., 15., 0.33, MUTED, label)
    }
    confirm(&d["broad"], 31);
    let mut rows = vec![("Distinct filenames", first), ("file: !ext:txt", &d["broad"])];
    for row in repeats {
        confirm(row, 31);
        let label = match row["case"].as_str().unwrap() {
            "common-17.rs" => "common-17.rs",
            "文档" => "文档",
            "FSearch" => "FSearch",
            "folder:" => "folder:",
            "folder: size:>1mb" => "folder: size:>1mb",
            _ => panic!("unknown synthetic query"),
        };
        rows.push((label, row))
    }
    for (i, (label, row)) in rows.into_iter().enumerate() {
        let y = 199. + i as f64 * 46.;
        view.bar(40., y, 848., 1., RULE);
        let ink = if i == 0 { BLUE } else { INK };
        let weight = if i == 0 { 0.34 } else { 0.0 };
        view.text(40., y + 11., 18., weight, ink, label);
        for (x, item) in [
            (-520., row["ns"].as_array().unwrap().len().to_string()),
            (-637., count(value(row, "hits_per_query"))),
            (-760., ms(value(row, "p50_ns"))),
            (-886., ms(value(row, "p95_ns"))),
        ] {
            view.text(x, y + 11., 18., weight, ink, &item);
        }
    }
    view.bar(40., 521., 848., 1., RULE);
    view.text(
        40.,
        542.,
        16.,
        0.24,
        INK,
        "Each distinct query found its intended file. Other rows repeat a query after one warm-up.",
    );
    view.text(
        40.,
        570.,
        15.,
        0.,
        MUTED,
        "Times include parsing, matching and ranking. They exclude disk scans, index preparation and display.",
    );
    view.text(
        40.,
        594.,
        14.,
        0.,
        MUTED,
        &format!("Reproduce with   verify {} --scale results.json", value(d, "files")),
    );
    view.capture(&dir.join("Benchmark.png"))
}
unsafe fn header(d: &Value, dir: &Path, dark: bool) {
    let (bg, ink, mute, main, border) =
        if dark { (0x142931, 0xf1f9fb, 0xc2d9de, 0x86dfdc, 0x33505b) } else { (0xedfaf9, INK, MUTED, BLUE, 0xcee5e6) };
    let view = View::new(1040., 273., bg);
    view.icon(18., 12., 249., &dir.join("All.png"));
    view.text(277., 17., 83., 0.56, ink, "All");
    view.text(279., 117., 25., 0.05, ink, "Find files on your Mac and connected drives.");
    view.bar(279., 172., 716., 1., border);
    let numbers = [
        (279., count(value(d, "files")), "Synthetic files"),
        (509., ms(value(&d["distinct"], "p50_ns")), "Median query"),
        (697., "101 / 101".to_owned(), "Targets found"),
        (879., "10".to_owned(), "Languages"),
    ];
    for (x, n, caption) in numbers {
        view.text(x, 188., 26., 0.39, main, &n);
        view.text(x, 224., 16., 0.06, mute, caption);
    }
    view.capture(&dir.join(if dark { "All-dark.png" } else { "All-light.png" }));
}
fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
    let file = std::env::args_os().nth(1).expect("report <benchmark JSON from verify --scale> | --archive");
    if file == "--archive" {
        let mode = std::env::args().nth(2);
        assert!(mode.is_none() || mode.as_deref() == Some("--replay"));
        objc2::rc::autoreleasepool(|_| unsafe {
            let app = obj![class!(NSApplication), sharedApplication];
            let _: bool = msg_send![&*app,setActivationPolicy:1isize];
            archive::run(&dir, mode.is_some());
        });
        return;
    }
    let data: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(data["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(data["corpus"], "synthetic");
    assert_eq!(data["queries"].as_array().unwrap().len(), 101);
    objc2::rc::autoreleasepool(|_| unsafe {
        let app = obj![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![&*app,setActivationPolicy:1isize];
        report(&data, &dir);
        header(&data, &dir, false);
        header(&data, &dir, true);
        if let Some(mode) = std::env::args().nth(2) {
            assert!(matches!(mode.as_str(), "--sweep" | "--replay"));
            sweep::run(&data, &dir, mode == "--replay");
        }
    })
}
