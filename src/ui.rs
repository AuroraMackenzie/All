//! The native UI. All AppKit objects and delegate calls stay on the main
//! thread. Worker messages contain only Rust values and immutable snapshots.
#![allow(unsafe_op_in_unsafe_fn)]
use all_locale::{Key, LANGUAGES, Language, tr};
use all_search::{
    catalog::{Catalog, Row, ext},
    config::{self, Bookmark, Mode, Prefs, Sort},
    dates,
    query::TYPES,
    search::{self, Cancel, Request, Results},
    server::Ctx,
};
#[path = "list_job.rs"]
mod list_job;
use list_job::{ListJob, Outcome};
use objc2::{
    DefinedClass, MainThreadOnly, class, define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyObject, Sel},
    sel,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::{
    cell::{Cell, OnceCell, RefCell},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "Quartz", kind = "framework")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(
        queue: *mut std::ffi::c_void,
        context: *mut std::ffi::c_void,
        callback: extern "C" fn(*mut std::ffi::c_void),
    );
    fn NSRectFillUsingOperation(rect: NSRect, operation: usize);
}
type Obj = AnyObject;
type Id = Retained<Obj>;
const NIL: *mut Obj = std::ptr::null_mut();
const CMD: usize = 1 << 20;
const SHIFT: usize = 1 << 17;
const OPTION: usize = 1 << 19;
macro_rules! send {($($t:tt)*)=>{{let _:()=msg_send![$($t)*];}}}
macro_rules! obj {($($t:tt)*)=>{{let x:Id=msg_send![$($t)*];x}}}
macro_rules! view {($cls:ident,$rect:expr)=>{{let a:Allocated<Obj>=msg_send![class!($cls),alloc];obj![a,initWithFrame:$rect]}}}
fn ns(v: &str) -> Retained<NSString> {
    NSString::from_str(v)
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
unsafe fn value(v: &Obj) -> String {
    let s: Retained<NSString> = msg_send![v, stringValue];
    s.to_string()
}
unsafe fn set(v: &Obj, s: &str) {
    send![v,setStringValue:&*ns(s)]
}
unsafe fn add(parent: &Obj, child: &Obj, mask: usize) {
    send![child,setAutoresizingMask:mask];
    send![parent,addSubview:child]
}
// System-provided controls consult the process argument domain. This
// override is volatile, so it never changes the user's macOS language.
unsafe fn native_language(language: Language) {
    let defaults = obj![class!(NSUserDefaults), standardUserDefaults];
    let domain = ns("NSArgumentDomain");
    let current = obj![&*defaults,volatileDomainForName:&*domain];
    let values = obj![class!(NSMutableDictionary),dictionaryWithDictionary:&*current];
    let names = obj![class!(NSArray),arrayWithObject:&*ns(language.code())];
    send![&*values,setObject:&*names,forKey:&*ns("AppleLanguages")];
    send![&*defaults,removeVolatileDomainForName:&*domain];
    send![&*defaults,setVolatileDomain:&*values,forName:&*domain];
}
const CATEGORY_KEYS: [Key; 11] = [
    Key::CatFile,
    Key::CatFolder,
    Key::CatDocument,
    Key::CatImage,
    Key::CatAudio,
    Key::CatVideo,
    Key::CatArchive,
    Key::CatApp,
    Key::CatCode,
    Key::CatFont,
    Key::CatLink,
];
const LANGUAGE_TAG: isize = 300;
unsafe fn app() -> Id {
    obj![class!(NSApplication), sharedApplication]
}
unsafe fn title(v: &Obj, s: &str) {
    send![v,setTitle:&*ns(s)]
}
unsafe fn url(p: &str) -> Id {
    obj![class!(NSURL),fileURLWithPath:&*ns(p)]
}
unsafe fn path(url: &Obj) -> PathBuf {
    let s: Retained<NSString> = msg_send![url, path];
    PathBuf::from(s.to_string())
}
unsafe fn symbol(name: &str) -> Id {
    let image: Option<Id> =
        msg_send![class!(NSImage),imageWithSystemSymbolName:&*ns(name),accessibilityDescription:NIL];
    image.unwrap_or_else(|| obj![class!(NSImage),imageWithSystemSymbolName:&*ns("doc"),accessibilityDescription:NIL])
}
unsafe fn label(text: &str, frame: NSRect, size: f64, secondary: bool) -> Id {
    let x = obj![class!(NSTextField),labelWithString:&*ns(text)];
    send![&*x,setFrame:frame];
    send![&*x,setFont:&*obj![class!(NSFont),systemFontOfSize:size]];
    send![&*x,setLineBreakMode:5isize];
    if secondary {
        send![&*x,setTextColor:&*obj![class!(NSColor),secondaryLabelColor]]
    }
    x
}
unsafe fn alert(text: &str, detail: &str, button: &str) -> bool {
    let a = obj![class!(NSAlert), new];
    send![&*a,setMessageText:&*ns(text)];
    send![&*a,setInformativeText:&*ns(detail)];
    let _ = obj![&*a,addButtonWithTitle:&*ns(button)];
    if button != tr!(Ok) {
        let _ = obj![&*a,addButtonWithTitle:&*ns(tr!(Cancel))];
    }
    let v: isize = msg_send![&*a, runModal];
    v == 1000
}
/// Finder has no terminal in which to display a settings or permission
/// error. Keep the existing settings intact and explain where data lives.
pub fn startup_error(message: &str) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    objc2::rc::autoreleasepool(|_| unsafe {
        let application = app();
        let _: bool = msg_send![&*application,setActivationPolicy:0isize];
        send![&*application,activateIgnoringOtherApps:true];
        let detail = tr!(StorageHelp, message);
        alert(tr!(StartupFailed), &detail, tr!(Ok));
    });
}

unsafe fn form(text: &str, info: &str, items: &[(&str, &str)], ok: &str) -> Option<Vec<String>> {
    let a = obj![class!(NSAlert), new];
    send![&*a,setMessageText:&*ns(text)];
    send![&*a,setInformativeText:&*ns(info)];
    let widest = items
        .iter()
        .map(|(name, _)| {
            let probe = label(name, rect(0., 0., 300., 18.), 12., true);
            let size: NSSize = msg_send![&*probe, fittingSize];
            size.width.ceil()
        })
        .fold(92f64, f64::max)
        .min(218.);
    let panel = view!(NSView, rect(0., 0., widest + 302., items.len() as f64 * 34.));
    let mut inputs: Vec<Id> = vec![];
    for (i, (name, default)) in items.iter().enumerate() {
        let y = (items.len() - 1 - i) as f64 * 34. + 4.;
        add(&panel, &label(name, rect(0., y + 3., widest, 18.), 12., true), 0);
        let field = view!(NSTextField, rect(widest + 12., y, 290., 24.));
        set(&field, default);
        send![&*field,setUsesSingleLineMode:true];
        if let Some(prior) = inputs.last() {
            send![&**prior,setNextKeyView:&*field]
        }
        add(&panel, &field, 0);
        inputs.push(field)
    }
    send![&*a,setAccessoryView:&*panel];
    let _ = obj![&*a,addButtonWithTitle:&*ns(ok)];
    let _ = obj![&*a,addButtonWithTitle:&*ns(tr!(Cancel))];
    send![&*obj![&*a,window],setInitialFirstResponder:&*inputs[0]];
    let result: isize = msg_send![&*a, runModal];
    if result != 1000 {
        return None;
    }
    Some(inputs.iter().map(|x| value(x)).collect())
}
unsafe fn choose(folder: bool, many: bool, why: &str) -> Vec<PathBuf> {
    let p = obj![class!(NSOpenPanel), openPanel];
    send![&*p,setCanChooseFiles:!folder];
    send![&*p,setCanChooseDirectories:folder];
    send![&*p,setAllowsMultipleSelection:many];
    send![&*p,setMessage:&*ns(why)];
    send![&*p,setPrompt:&*ns(tr!(Choose))];
    let v: isize = msg_send![&*p, runModal];
    if v != 1 {
        return vec![];
    }
    let urls = obj![&*p, URLs];
    let len: usize = msg_send![&*urls, count];
    (0..len).map(|i| path(&*obj![&*urls,objectAtIndex:i])).collect()
}
unsafe fn save_url() -> Option<PathBuf> {
    let p = obj![class!(NSSavePanel), savePanel];
    send![&*p,setNameFieldStringValue:&*ns("All.efu")];
    send![&*p,setPrompt:&*ns(tr!(Save))];
    send![&*p,setMessage:&*ns(tr!(FormatHint))];
    let v: isize = msg_send![&*p, runModal];
    (v == 1).then(|| path(&*obj![&*p, URL]))
}
const COLUMNS: [(&str, all_locale::Key, f64, Sort); 8] = [
    ("name", all_locale::Key::Name, 295., Sort::Name),
    ("parent", all_locale::Key::Location, 322., Sort::Path),
    ("size", all_locale::Key::Size, 94., Sort::Size),
    ("time", all_locale::Key::Modified, 158., Sort::Modified),
    ("type", all_locale::Key::Extension, 82., Sort::Extension),
    ("created", all_locale::Key::Created, 158., Sort::Created),
    ("runs", all_locale::Key::Opens, 83., Sort::Runs),
    ("last", all_locale::Key::LastOpened, 158., Sort::LastRun),
];
fn icon(r: &Row) -> (&'static str, bool) {
    if r.kind & 3 == 2 {
        return ("link", false);
    }
    if r.folder() {
        return if ext(r.name()).eq_ignore_ascii_case("app") { ("app.dashed", true) } else { ("folder.fill", true) };
    }
    match ext(r.name()).to_lowercase().as_str() {
        "rs" | "go" | "swift" | "html" | "c" | "cpp" | "js" | "ts" | "py" | "toml" | "json" | "xml" => {
            ("chevron.left.forwardslash.chevron.right", false)
        }
        "jpg" | "png" | "heic" | "webp" | "svg" | "jpeg" | "tif" | "gif" | "avif" => ("photo", false),
        "zip" | "tar" | "gz" | "rar" | "7z" | "dmg" => ("doc.zipper", false),
        "mp3" | "wav" | "ogg" | "flac" | "m4a" => ("music.note", false),
        "mp4" | "mov" | "mkv" | "avi" => ("film", false),
        "pdf" | "md" | "doc" | "txt" | "rtf" | "docx" => ("doc.text", false),
        _ => ("doc", false),
    }
}
type Answer = (u64, Result<Results, String>);
struct Ui {
    window: Id,
    table: Id,
    field: Id,
    mode: Id,
    filter: Id,
    bar: Id,
    stat: Id,
    scope: Id,
    empty: Id,
    progress: Id,
    more: Id,
    status_item: RefCell<Option<Id>>,
    shortcut: RefCell<Option<crate::hotkey::Registration>>,
    columns: Vec<Id>,
    preview: RefCell<Option<(Id, Id)>>,
    prefs: RefCell<Prefs>,
    data: PathBuf,
    cx: Arc<Ctx>,
    rows: RefCell<Arc<Results>>,
    job: RefCell<Option<ListJob>>,
    job_time: Cell<Instant>,
    cancel: RefCell<Cancel>,
    tasks: Sender<(u64, Request)>,
    answers: Receiver<Answer>,
    seq: Cell<u64>,
    busy: Cell<bool>,
    offline: RefCell<Option<Arc<Catalog>>>,
    warm: std::sync::mpsc::SyncSender<()>,
    epoch: Arc<AtomicU64>,
    seen: Cell<u64>,
    ready: Cell<bool>,
    last_status: Cell<Instant>,
    last_edit: Cell<Instant>,
    limit: Cell<usize>,
    test: Option<PathBuf>,
    gallery: bool,
    step: Cell<usize>,
    started: Instant,
    restore: RefCell<Vec<Bookmark>>,
    forward: RefCell<Vec<Bookmark>>,
    menu_items: RefCell<Vec<(isize, Id)>>,
    history_menu: Id,
    bookmark_menu: Id,
    previewing: Cell<bool>,
    last_query: RefCell<String>,
    initializing: Cell<bool>,
}
define_class!(
    #[unsafe(super=NSObject)]
    #[thread_kind=MainThreadOnly]
    #[ivars=OnceCell<Box<Ui>>]
    struct Controller;
    impl Controller {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn count(&self,_t:&Obj)->isize{self.ivars().get().map_or(0,|ui|ui.rows.borrow().len() as isize)}
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(&self,_t:&Obj,c:&Obj,i:isize)->Option<Id>{unsafe{self.ui().cell(c,i as usize)}}
        #[unsafe(method_id(tableView:pasteboardWriterForRow:))]
        fn drag(&self,_t:&Obj,i:isize)->Option<Id>{unsafe{self.ui().rows.borrow().row(i as usize).filter(|r|r.source.is_empty()).map(|r|url(&r.path))}}
        #[unsafe(method(tableView:didClickTableColumn:))]
        fn sort(&self,_t:&Obj,c:&Obj){unsafe{
            let u=self.ui();
            if let Some(i)=u.columns.iter().position(|x|std::ptr::eq(&**x,c)){
                u.sort(COLUMNS[i].3)
            }
        }}
        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selected(&self,_n:&Obj){unsafe{if let Some(u)=self.ivars().get(){u.selection_changed()}}}
        #[unsafe(method(controlTextDidChange:))]
        fn edited(&self,_n:&Obj){unsafe{
            let u=self.ui();if !u.initializing.get(){u.last_edit.set(Instant::now());u.limit.set(1000);u.submit()}
        }}
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self,_:&Obj,_:&Obj,s:Sel)->bool{unsafe{
            let u=self.ui();
            if s==sel!(moveDown:)||s==sel!(moveUp:){u.focus_row(s==sel!(moveDown:));true}
            else if s==sel!(insertNewline:){u.remember();if u.focus_row(true){u.action(10,self)}true}
            else if s==sel!(cancelOperation:){set(&u.field,"");u.submit();true}
            else{false}
        }}
        #[unsafe(method(dispatchAction:))]
        fn action(&self,sender:&Obj){unsafe{
            let tag:isize=msg_send![sender,tag];self.ui().action(tag,self)
        }}
        #[unsafe(method(openResult:))]
        fn double(&self,sender:&Obj){unsafe{
            let row:isize=msg_send![sender,clickedRow];
            if row>=0 {
                let u=self.ui();
                let col:isize=msg_send![sender,clickedColumn];
                let parent:isize=msg_send![sender,columnWithIdentifier:&*ns("parent")];
                let reveal=u.prefs.borrow().reveal_path&&col>=0&&col==parent;
                u.action(if reveal{11}else{10},self)
            }
        }}
        #[unsafe(method(menuWillOpen:))]
        fn opening(&self,_menu:&Obj){unsafe{
            let t=&*self.ui().table;
            let row:isize=msg_send![t,clickedRow];
            if row<0 {send![t,deselectAll:NIL];return}
            let selected:bool=msg_send![t,isRowSelected:row];
            if !selected{
                let indexes=obj![class!(NSIndexSet),indexSetWithIndex:row as usize];
                send![t,selectRowIndexes:&*indexes,byExtendingSelection:false]
            }
        }}
        #[unsafe(method(updateAll:))]
        fn tick(&self,t:&Obj){unsafe{self.ui().tick(self,t)}}
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self,_:&Obj,visible:bool)->bool{unsafe{
            if !visible&&let Some(u)=self.ivars().get(){u.raise_window()}
            true
        }}
        #[unsafe(method(windowDidResize:))]
        fn resize(&self,_:&Obj){unsafe{
            if let Some(u)=self.ivars().get() && let Ok(p)=u.prefs.try_borrow(){
                u.update_hint(&p)
            }
        }}
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self,_:&Obj)->bool{unsafe{
            if let Some(u)=self.ivars().get()&&u.resident(){
                u.remember();u.persist();
                if let Some((preview,_))=&*u.preview.borrow(){send![&**preview,orderOut:NIL]}
                u.previewing.set(false);
                send![&*u.window,orderOut:NIL];false
            }else{true}
        }}
        #[unsafe(method(windowWillClose:))]
        fn close(&self,_:&Obj){unsafe{
            if let Some(u)=self.ivars().get(){u.remember();u.persist()}
            send![&*app(),terminate:NIL]
        }}
        #[unsafe(method(applicationWillTerminate:))]
        fn quit(&self,_:&Obj){unsafe{
            if let Some(u)=self.ivars().get(){u.remember();u.persist();u.unregister();if let Some(job)=u.job.take(){job.shutdown()}u.cx.engine.shutdown(Duration::from_millis(180));}
        }}
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn on_close(&self,_:&Obj)->bool{!self.ivars().get().is_some_and(|u|u.resident())}
    }
);
impl Controller {
    fn ui(&self) -> &Ui {
        self.ivars().get().expect("controller connected")
    }
}

// A completion wakes AppKit immediately, even when the idle timer is
// coalesced. No AppKit object crosses from the main thread to a worker.
thread_local! {static ACTIVE:OnceCell<Retained<Controller>>=const{OnceCell::new()};}
extern "C" fn ready_on_main(_: *mut std::ffi::c_void) {
    ACTIVE.with(|c| {
        if let Some(d) = c.get() {
            unsafe { d.ui().deliver() }
        }
    })
}
pub(crate) fn raise_from_shortcut() {
    extern "C" fn raise(_: *mut std::ffi::c_void) {
        ACTIVE.with(|cell| {
            if let Some(d) = cell.get() {
                unsafe { d.ui().raise_window() }
            }
        })
    }
    unsafe { dispatch_async_f((&raw const _dispatch_main_q).cast_mut().cast(), std::ptr::null_mut(), raise) }
}
unsafe extern "C-unwind" fn table_key(view: *mut Obj, _: Sel, event: *mut Obj) {
    let (view, event) = (&*view, &*event);
    let code: u16 = msg_send![event, keyCode];
    let mods: usize = msg_send![event, modifierFlags];
    if mods & (CMD | OPTION | (1usize << 18)) == 0 && matches!(code, 36 | 76 | 49 | 53) {
        ACTIVE.with(|c| {
            if let Some(d) = c.get() {
                let tag = match code {
                    36 | 76 => 10,
                    49 => 12,
                    _ => 30,
                };
                d.ui().action(tag, d)
            }
        });
    } else {
        send![super(view,class!(NSTableView)),keyDown:event]
    }
}
unsafe extern "C-unwind" fn copy_selected(_view: *mut Obj, _: Sel, _sender: *mut Obj) {
    ACTIVE.with(|c| {
        if let Some(d) = c.get() {
            d.ui().action(16, d)
        }
    })
}
unsafe fn result_table(frame: NSRect) -> Id {
    let mut cls = objc2::runtime::ClassBuilder::new(c"AllResultTable", class!(NSTableView)).unwrap();
    cls.add_method(sel!(keyDown:), table_key as unsafe extern "C-unwind" fn(*mut Obj, Sel, *mut Obj));
    cls.add_method(sel!(copy:), copy_selected as unsafe extern "C-unwind" fn(*mut Obj, Sel, *mut Obj));
    let a: Allocated<Obj> = msg_send![cls.register(), alloc];
    obj![a,initWithFrame:frame]
}

unsafe fn menu(s: &str) -> Id {
    let m = obj![class!(NSMenu), new];
    title(&m, s);
    send![&*m,setAutoenablesItems:false];
    m
}
unsafe fn item(m: &Obj, s: &str, key: &str, mods: usize, target: Option<&Controller>, tag: isize, action: Sel) -> Id {
    let a: Allocated<Obj> = msg_send![class!(NSMenuItem), alloc];
    let x = obj![a,initWithTitle:&*ns(s),action:action,keyEquivalent:&*ns(key)];
    send![&*x,setKeyEquivalentModifierMask:mods];
    send![&*x,setTag:tag];
    if let Some(d) = target {
        send![&*x,setTarget:d]
    }
    send![m,addItem:&*x];
    x
}
unsafe fn separator(m: &Obj) {
    send![m,addItem:&*obj![class!(NSMenuItem),separatorItem]]
}
unsafe fn submenu(m: &Obj, name: &str, child: &Obj) {
    let item = obj![class!(NSMenuItem), new];
    title(&item, name);
    send![&*item,setSubmenu:child];
    send![m,addItem:&*item]
}
unsafe fn button(name: &str, sym: &str, frame: NSRect, tag: isize, d: &Controller) -> Id {
    let b = obj![class!(NSButton),buttonWithTitle:&*ns(name),target:d,action:sel!(dispatchAction:)];
    send![&*b,setTag:tag];
    send![&*b,setFrame:frame];
    send![&*b,setBezelStyle:1usize];
    if !sym.is_empty() {
        send![&*b,setImage:&*symbol(sym)];
        send![&*b,setImagePosition:2usize]
    }
    b
}
impl Ui {
    unsafe fn entries(&self, d: &Controller, m: &Obj, items: &[(isize, &str, &str, usize)]) {
        for &(tag, s, key, mods) in items {
            if tag == 0 {
                separator(m);
                continue;
            }
            let x = item(m, s, key, mods, Some(d), tag, sel!(dispatchAction:));
            if (40..=89).contains(&tag) || matches!(tag, 23..=26 | 115 | 117) {
                self.menu_items.borrow_mut().push((tag, x))
            }
        }
    }
    /// Rebuild menu titles in place without replacing the query, catalog,
    /// selection, or stored user labels. The next search updates row details.
    unsafe fn change_language(&self, lang: Language, d: &Controller) {
        if self.prefs.borrow().language == lang {
            return;
        }
        self.prefs.borrow_mut().language = lang;
        lang.activate();
        native_language(lang);
        self.initializing.set(true);
        for child in [&self.history_menu, &self.bookmark_menu] {
            let parent: Option<Id> = msg_send![&**child, supermenu];
            if let Some(parent) = parent {
                let pos: isize = msg_send![&*parent,indexOfItemWithSubmenu:&**child];
                if pos >= 0 {
                    let slot = obj![&*parent,itemAtIndex:pos];
                    send![&*slot,setSubmenu:NIL];
                }
            }
        }
        self.menu_items.borrow_mut().clear();
        title(&self.history_menu, tr!(History));
        title(&self.bookmark_menu, tr!(Bookmarks));
        let quick = obj![&*self.bar, menu];
        let count: isize = msg_send![&*quick, numberOfItems];
        for _ in 1..count {
            send![&*quick,removeItemAtIndex:1isize]
        }
        self.menus(d);
        self.localize_controls();
        self.controls();
        self.persist();
        send![&*self.table, reloadData];
        self.submit()
    }
    unsafe fn localize_controls(&self) {
        let labels = [tr!(Name), tr!(Fuzzy), tr!(Content)];
        let mut widths = [0.0; 3];
        for (i, s) in labels.iter().enumerate() {
            let tag = i as isize;
            send![&*self.mode,setLabel:&*ns(s),forSegment:tag];
            let measured = label(s, rect(0., 0., 400., 24.), 13., false);
            let size: NSSize = msg_send![&*measured, fittingSize];
            let width = (size.width.ceil() + 24.).clamp(58., 120.);
            send![&*self.mode,setWidth:width,forSegment:tag];
            widths[i] = width;
        }
        let bar: NSRect = msg_send![&*self.bar, frame];
        let mut filter: NSRect = msg_send![&*self.filter, frame];
        filter.size.width = 160.;
        filter.origin.x = bar.origin.x - filter.size.width - 5.;
        send![&*self.filter,setFrame:filter];
        let mut mode: NSRect = msg_send![&*self.mode, frame];
        mode.size.width = widths.iter().sum::<f64>() + 19.;
        mode.origin.x = filter.origin.x - mode.size.width - 8.;
        send![&*self.mode,setFrame:mode];
        let mut field: NSRect = msg_send![&*self.field, frame];
        field.size.width = (mode.origin.x - field.origin.x - 11.).max(112.);
        send![&*self.field,setFrame:field];
        send![&*self.field,setAccessibilityLabel:&*ns(tr!(Search))];
        send![&*self.bar,setToolTip:&*ns(tr!(SearchOptions))];
        send![&*self.bar,setAccessibilityLabel:&*ns(tr!(SearchOptions))];
        send![&*self.filter,setAccessibilityLabel:&*ns(tr!(AllTypes))];
        send![&*self.scope,setAccessibilityLabel:&*ns(tr!(Scope))];
        title(&self.more, tr!(More));
        if !self.ready.get() {
            set(&self.stat, tr!(GettingReady));
            set(&self.empty, tr!(LoadingIndex));
        }
        if let Some(item) = self.status_item.borrow().as_ref() {
            let button = obj![&**item, button];
            send![&*button,setToolTip:&*ns(tr!(OpenAll))];
        }
    }
    unsafe fn menus(&self, d: &Controller) {
        let root = menu("");
        let all = menu("All");
        let file = menu(tr!(File));
        let edit = menu(tr!(Edit));
        let search = menu(tr!(Search));
        let view = menu(tr!(View));
        let tools = menu(tr!(Tools));
        let help = menu(tr!(Help));
        let window = menu(tr!(Window));
        for (name, m) in [
            ("All", &all),
            (tr!(File), &file),
            (tr!(Edit), &edit),
            (tr!(View), &view),
            (tr!(Search), &search),
            (tr!(Bookmarks), &self.bookmark_menu),
            (tr!(History), &self.history_menu),
            (tr!(Tools), &tools),
            (tr!(Window), &window),
            (tr!(Help), &help),
        ] {
            submenu(&root, name, m)
        }
        let sys = |m: &Obj, name, key, mods, sel| {
            item(m, name, key, mods, None, -1, sel);
        };
        self.entries(d, &all, &[(100, tr!(About), "", 0), (0, "", "", 0), (101, tr!(IndexSettings), ",", CMD)]);
        let languages = menu(tr!(Language));
        for (i, lang) in LANGUAGES.iter().enumerate() {
            let x = item(&languages, lang.name(), "", 0, Some(d), LANGUAGE_TAG + i as isize, sel!(dispatchAction:));
            let state = isize::from(lang == &Language::current());
            send![&*x,setState:state];
        }
        submenu(&all, tr!(Language), &languages);
        separator(&all);
        sys(&all, tr!(HideAll), "h", CMD, sel!(hide:));
        sys(&all, tr!(HideOthers), "h", CMD | OPTION, sel!(hideOtherApplications:));
        sys(&all, tr!(ShowAll), "", 0, sel!(unhideAllApplications:));
        separator(&all);
        sys(&all, tr!(Quit), "q", CMD, sel!(terminate:));
        let files = [
            (10, tr!(Open), "o", CMD),
            (11, tr!(Reveal), "r", CMD),
            (12, tr!(QuickLook), "y", CMD),
            (13, tr!(GetInfo), "i", CMD),
            (0, "", "", 0),
            (14, tr!(CopyPath), "c", CMD | OPTION),
            (15, tr!(CopyName), "c", CMD | SHIFT),
            (16, tr!(CopyFile), "", 0),
            (17, tr!(CopyTo), "", 0),
            (18, tr!(MoveTo), "", 0),
            (19, tr!(RenameAction), "r", CMD | SHIFT),
            (20, tr!(TrashAction), "\u{8}", CMD),
            (0, "", "", 0),
            (21, tr!(SearchHere), "f", CMD | SHIFT),
        ];
        self.entries(d, &file, &[(22, tr!(NewWindow), "n", CMD), (0, "", "", 0)]);
        self.entries(d, &file, &files);
        let ctx = menu(tr!(File));
        self.entries(d, &ctx, &files);
        send![&*ctx,setDelegate:d];
        send![&*self.table,setMenu:&*ctx];
        self.entries(
            d,
            &file,
            &[
                (0, "", "", 0),
                (23, tr!(OpenList), "o", CMD | SHIFT),
                (24, tr!(CloseList), "", 0),
                (25, tr!(ExportResults), "e", CMD),
                (26, tr!(ExportSelected), "e", CMD | SHIFT),
                (117, tr!(CancelTransfer), ".", CMD),
            ],
        );
        separator(&file);
        sys(&file, tr!(CloseWindow), "w", CMD, sel!(performClose:));
        for (s, key, mods, sel) in [
            (tr!(Undo), "z", CMD, sel!(undo:)),
            (tr!(Redo), "z", CMD | SHIFT, sel!(redo:)),
            (tr!(Cut), "x", CMD, sel!(cut:)),
            (tr!(Copy), "c", CMD, sel!(copy:)),
            (tr!(Paste), "v", CMD, sel!(paste:)),
            (tr!(SelectAll), "a", CMD, sel!(selectAll:)),
        ] {
            sys(&edit, s, key, mods, sel)
        }
        self.entries(
            d,
            &edit,
            &[
                (0, "", "", 0),
                (27, tr!(Invert), "", 0),
                (28, tr!(CopyLocation), "", 0),
                (29, tr!(BatchRenameAction), "", 0),
            ],
        );
        self.entries(
            d,
            &search,
            &[
                (30, tr!(FocusSearch), "f", CMD),
                (31, tr!(AdvancedAction), "f", CMD | OPTION),
                (32, tr!(ClearQuery), "k", CMD),
                (33, tr!(ClearScope), "", 0),
                (0, "", "", 0),
                (40, tr!(NameMode), "1", CMD),
                (41, tr!(FuzzyMode), "2", CMD),
                (42, tr!(ContentMode), "3", CMD),
                (0, "", "", 0),
            ],
        );
        let matching = [
            (43, tr!(CaseSensitive), "c", CMD | SHIFT | OPTION),
            (44, tr!(WholeWord), "", 0),
            (45, tr!(FullPath), "p", CMD | SHIFT),
            (46, tr!(Diacritics), "", 0),
            (47, tr!(Regex), "x", CMD | SHIFT),
            (48, tr!(IgnoreSpaces), "", 0),
            (49, tr!(IgnorePunctuation), "", 0),
            (50, tr!(HideHidden), "h", CMD | SHIFT),
        ];
        self.entries(d, &search, &matching);
        self.entries(
            d,
            &search,
            &[
                (0, "", "", 0),
                (34, tr!(SaveFilterAction), "", 0),
                (35, tr!(DeleteFilter), "", 0),
                (36, tr!(LimitFolder), "l", CMD | SHIFT),
            ],
        );
        self.entries(
            d,
            &view,
            &[
                (51, tr!(FoldersFirst), "", 0),
                (52, tr!(Compact), "", 0),
                (54, tr!(AlwaysOnTop), "t", CMD | OPTION),
                (55, tr!(MenuBar), "", 0),
                (56, tr!(GlobalKey), "", 0),
                (0, "", "", 0),
                (58, tr!(ExactBytes), "", 0),
                (59, tr!(DoubleReveal), "", 0),
                (0, "", "", 0),
                (78, tr!(LargerText), "=", CMD),
                (79, tr!(SmallerText), "-", CMD),
                (80, tr!(ResetText), "0", CMD | OPTION),
                (0, "", "", 0),
            ],
        );
        let sorting = menu(tr!(SortBy));
        self.entries(
            d,
            &sorting,
            &[
                (60, tr!(Relevance), "", 0),
                (61, tr!(Name), "", 0),
                (62, tr!(Location), "", 0),
                (63, tr!(Size), "", 0),
                (64, tr!(Modified), "", 0),
                (65, tr!(Extension), "", 0),
                (66, tr!(Created), "", 0),
                (67, tr!(Opens), "", 0),
                (68, tr!(LastOpened), "", 0),
                (0, "", "", 0),
                (69, tr!(Descending), "", 0),
            ],
        );
        submenu(&view, tr!(SortBy), &sorting);
        let cols = menu(tr!(Columns));
        for (i, c) in COLUMNS.iter().enumerate().skip(1) {
            self.entries(d, &cols, &[(70 + i as isize, all_locale::text(c.1), "", 0)])
        }
        submenu(&view, tr!(Columns), &cols);
        self.entries(d, &view, &[(0, "", "", 0), (37, tr!(Refresh), "\u{f708}", 0), (38, tr!(MoreMatches), "", 0)]);
        self.entries(
            d,
            &tools,
            &[
                (101, tr!(IndexSettings), "", 0),
                (115, tr!(Automatic), "", 0),
                (102, tr!(ChooseRoots), "l", CMD),
                (103, tr!(AddRoots), "", 0),
                (104, tr!(ExcludeFolder), "", 0),
                (105, tr!(ClearExclusions), "", 0),
                (106, tr!(Rebuild), "", 0),
                (107, tr!(SaveIndex), "s", CMD | SHIFT),
                (108, tr!(IndexStatus), "", 0),
                (0, "", "", 0),
                (109, tr!(FindDuplicateNames), "", 0),
                (110, tr!(FindDuplicateSizes), "", 0),
                (111, tr!(FindDuplicateContent), "", 0),
                (112, tr!(FindEmpty), "", 0),
                (116, tr!(FindPartial), "", 0),
            ],
        );
        sys(&window, tr!(Minimize), "m", CMD, sel!(performMiniaturize:));
        sys(&window, tr!(Zoom), "", 0, sel!(performZoom:));
        self.entries(
            d,
            &help,
            &[
                (113, tr!(SyntaxHelp), "/", CMD),
                (114, tr!(UserGuide), "", 0),
                (0, "", "", 0),
                (118, tr!(License), "", 0),
                (119, tr!(SourceCode), "", 0),
            ],
        );
        self.rebuild_menus(d);
        send![&*app(),setMainMenu:&*root];
        send![&*app(),setWindowsMenu:&*window];
        let quick = obj![&*self.bar, menu];
        self.entries(d, &quick, &[(31, tr!(AdvancedAction), "", 0), (0, "", "", 0)]);
        for &(tag, s, _, _) in &matching {
            self.entries(d, &quick, &[(tag, s, "", 0)])
        }
        self.entries(
            d,
            &quick,
            &[
                (0, "", "", 0),
                (90, tr!(BookmarkSearch), "", 0),
                (25, tr!(ExportResults), "", 0),
                (32, tr!(ClearQuery), "", 0),
                (113, tr!(Syntax), "", 0),
            ],
        );
        self.sync_checks()
    }
    unsafe fn rebuild_menus(&self, d: &Controller) {
        let h = &*self.history_menu;
        let b = &*self.bookmark_menu;
        send![h, removeAllItems];
        send![b, removeAllItems];
        self.menu_items.borrow_mut().retain(|(tag, _)| *tag != 53);
        self.entries(
            d,
            b,
            &[
                (90, tr!(BookmarkSearch), "d", CMD),
                (91, tr!(RemoveBookmarkAction), "", 0),
                (92, tr!(SetHome), "", 0),
                (93, tr!(Home), "0", CMD),
                (94, tr!(ResetHome), "", 0),
            ],
        );
        self.entries(
            d,
            h,
            &[
                (95, tr!(Back), "[", CMD),
                (96, tr!(Forward), "]", CMD),
                (97, tr!(Recents), "", 0),
                (98, tr!(ClearHistoryAction), "", 0),
                (53, tr!(PauseHistory), "", 0),
            ],
        );
        let p = self.prefs.borrow();
        if !p.bookmarks.is_empty() {
            separator(b)
        }
        for (i, f) in p.bookmarks.iter().enumerate() {
            self.entries(d, b, &[(1000 + i as isize, &f.name, "", 0)])
        }
        if !p.history.is_empty() {
            separator(h)
        }
        for (i, e) in p.history.iter().take(32).enumerate() {
            let t: String = e.query.chars().take(75).collect();
            self.entries(d, h, &[(2000 + i as isize, &t, "", 0)])
        }
        drop(p);
        self.sync_checks()
    }
    unsafe fn sync_checks(&self) {
        let p = self.prefs.borrow();
        let o = &p.options;
        for (tag, x) in self.menu_items.borrow().iter() {
            let on = match *tag {
                115 => p.roots.is_empty(),
                40 => o.mode == Mode::Exact,
                41 => o.mode == Mode::Fuzzy,
                42 => o.mode == Mode::Content,
                43 => o.case,
                44 => o.word,
                45 => o.path,
                46 => o.accents,
                47 => o.regex,
                48 => o.no_space,
                49 => o.no_punct,
                50 => o.hide_hidden,
                51 => o.folders_first,
                52 => p.dense,
                53 => p.private,
                54 => p.floating,
                55 => p.menu_bar,
                56 => p.shortcut,
                58 => p.exact_bytes,
                59 => p.reveal_path,
                60 => o.sort == Sort::Rank,
                61..=68 => COLUMNS[(*tag - 61) as usize].3 == o.sort,
                69 => o.reverse,
                71..=77 => !p.columns.iter().any(|s| s == COLUMNS[(*tag - 70) as usize].0),
                _ => false,
            };
            let enabled = match *tag {
                23..=26 => self.job.borrow().is_none(),
                117 => self.job.borrow().is_some(),
                43 | 44 | 47 => o.mode != Mode::Fuzzy,
                45 | 46 | 48 | 49 => o.mode == Mode::Exact,
                _ => true,
            };
            send![&**x,setEnabled:enabled];
            send![&**x,setState:(enabled&&on) as isize]
        }
        for (i, c) in self.columns.iter().enumerate() {
            let (key, label, _, sort) = COLUMNS[i];
            let label = all_locale::text(label);
            let s = if o.sort == sort { if o.reverse { "  ↓" } else { "  ↑" } } else { "" };
            title(c, &format!("{label}{s}"));
            if i > 0 {
                send![&**c,setHidden:p.columns.iter().any(|k|k==key)]
            }
        }
        let zoom = f64::from(p.zoom.clamp(-2, 6));
        let height = (if p.dense { 21f64 } else { 27f64 }) + zoom * 1.5;
        send![&*self.table,setRowHeight:height];
        self.update_hint(&p);
        self.update_scope(&p)
    }
    unsafe fn update_hint(&self, p: &Prefs) {
        let o = &p.options;
        let text = if o.mode == Mode::Fuzzy {
            tr!(FuzzyHint)
        } else if o.mode == Mode::Content {
            tr!(ContentHint)
        } else if o.regex {
            tr!(RegexHint)
        } else if o.path {
            tr!(PathHint)
        } else {
            tr!(SearchHint)
        };
        let field: NSRect = msg_send![&*self.field, frame];
        let hint = label(text, rect(0., 0., 600., 20.), 15., false);
        let size: NSSize = msg_send![&*hint, fittingSize];
        let brief = if o.mode == Mode::Fuzzy {
            tr!(Fuzzy)
        } else if o.mode == Mode::Content {
            tr!(Content)
        } else {
            tr!(Search)
        };
        let displayed = if size.width + 60. <= field.size.width { text } else { brief };
        send![&*self.field,setPlaceholderString:&*ns(displayed)];
        send![&*self.field,setToolTip:&*ns(text)];
    }
    unsafe fn update_scope(&self, p: &Prefs) {
        use std::os::unix::ffi::OsStrExt;
        let o = &p.options;
        let active = fsearch::volumes::current();
        let updating = !fsearch::volumes::busy().is_empty();
        let offline = self.offline.borrow().is_some();
        let mut location = if offline {
            tr!(OfflineList).into()
        } else if let Some(v) = &o.within {
            tr!(OnlyScope, v.file_name().unwrap_or_default().to_string_lossy())
        } else if p.roots.is_empty() {
            if active.is_empty() { tr!(ThisMac).to_owned() } else { tr!(MacAndVolumes, active.len()) }
        } else if active.is_empty() {
            tr!(Waiting).to_owned()
        } else if p.roots.len() == 1 {
            p.roots[0].file_name().map_or_else(|| tr!(StartupDisk).to_owned(), |v| v.to_string_lossy().into_owned())
        } else {
            tr!(LocationCount, active.len(), p.roots.len())
        };
        let mut tip = scope_details(p);
        if !offline && updating {
            location.push_str(tr!(Updating))
        } else if !offline && self.ready.get() {
            let path = o
                .within
                .as_deref()
                .or_else(|| (p.roots.len() == 1).then(|| p.roots[0].as_path()))
                .unwrap_or_else(|| Path::new("/"));
            let value = if o.within.is_none() && p.roots.len() > 1 {
                self.cx.snapshot().ok().and_then(|c| c.scope_total())
            } else {
                self.cx.engine.total_for(path.as_os_str().as_bytes())
            };
            if let Some(t) = value {
                let prefix = if t.partial { "≥ " } else { "" };
                tip.push_str(&tr!(IndexedBytes, prefix, t.bytes));
                if !p.roots.is_empty() && !active.is_empty() || o.within.is_some() {
                    location.push_str(&format!(" · {prefix}{}", dates::size(t.bytes)))
                }
            }
        }
        title(&self.scope, &format!("  {location}"));
        let mut frame: NSRect = msg_send![&*self.scope, frame];
        let fit: NSSize = msg_send![&*obj![&*self.scope, cell], cellSize];
        let w = (fit.width + 4.).clamp(54., 225.);
        frame.origin.x += frame.size.width - w;
        frame.size.width = w;
        send![&*self.scope,setFrame:frame];
        send![&*self.scope,setToolTip:&*ns(&tip)];
    }
}

pub fn run(cx: Arc<Ctx>, mut prefs: Prefs, data: PathBuf, req: Request, test: Option<PathBuf>) -> Result<(), String> {
    let mt = MainThreadMarker::new().ok_or(tr!(MainThread))?;
    let c = Controller::alloc(mt).set_ivars(OnceCell::new());
    let d: Retained<Controller> = unsafe { msg_send![super(c), init] };
    let test_mode = test.is_some();
    let gallery = test_mode && req.offline.is_some();
    if !data.join("settings.json").exists() {
        prefs.columns = COLUMNS[4..].iter().map(|c| c.0.to_string()).collect()
    }
    let initial = if !req.query.is_empty() {
        req.query.clone()
    } else if let Some(home) = prefs.home.clone() {
        prefs.options = home.options;
        home.query
    } else {
        String::new()
    };
    let epoch = Arc::new(AtomicU64::new(0));
    let changed = epoch.clone();
    // One coalescing worker handles both initial preparation and a replaced
    // immutable base after volume changes or compaction.
    let (warm, requests) = std::sync::mpsc::sync_channel::<()>(1);
    let watcher = warm.clone();
    let target = Arc::downgrade(&cx);
    std::thread::Builder::new()
        .name("All index preparation".into())
        .spawn(move || {
            while requests.recv().is_ok() {
                let Some(cx) = target.upgrade() else { break };
                search::prime(&cx)
            }
        })
        .map_err(|e| e.to_string())?;
    cx.engine.on_change(move |_| {
        changed.fetch_add(1, Ordering::Relaxed);
        let _ = watcher.try_send(());
    });
    let (tasks, rx) = channel::<(u64, Request)>();
    let (tx, answers) = channel::<Answer>();
    let worker = cx.clone();
    std::thread::Builder::new()
        .name("All search".into())
        .spawn(move || {
            fsearch::no_materialize();
            unsafe {
                libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
            }
            while let Ok(mut job) = rx.recv() {
                for latest in rx.try_iter() {
                    job = latest
                }
                let (id, r) = job;
                if r.cancel.stale() {
                    continue;
                }
                let answer = search::execute(&worker, &r);
                if !r.cancel.stale() {
                    if tx.send((id, answer)).is_err() {
                        break;
                    }
                    unsafe {
                        dispatch_async_f(
                            (&raw const _dispatch_main_q).cast_mut().cast(),
                            std::ptr::null_mut(),
                            ready_on_main,
                        )
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    unsafe {
        native_language(prefs.language);
        let app = app();
        let _: bool = msg_send![&*app,setActivationPolicy:if test_mode {1isize} else {0isize}];
        let a: Allocated<Obj> = msg_send![class!(NSWindow), alloc];
        let window = obj![a,initWithContentRect:rect(0.,0.,960.,626.),styleMask:15usize,backing:2usize,defer:false];
        send![&*window,setReleasedWhenClosed:false];
        send![&*window,setContentMinSize:NSSize::new(725.,360.)];
        title(&window, "All");
        let content = obj![&*window, contentView];
        let field = view!(NSSearchField, rect(17., 578., 522., 32.));
        send![&*field,setControlSize:3isize];
        send![&*field,setFont:&*obj![class!(NSFont),systemFontOfSize:15f64]];
        send![&*field,setSendsSearchStringImmediately:true];
        send![&*field,setMaximumRecents:0isize];
        send![&*field,setAccessibilityLabel:&*ns(tr!(Search))];
        set(&field, &initial);
        add(&content, &field, 2 | 8);
        let mode = view!(NSSegmentedControl, rect(551., 578., 200., 32.));
        send![&*mode,setSegmentCount:3isize];
        send![&*mode,setTrackingMode:0isize];
        for (i, s) in [tr!(Name), tr!(Fuzzy), tr!(Content)].iter().enumerate() {
            send![&*mode,setLabel:&*ns(s),forSegment:i as isize];
            send![&*mode,setWidth:61f64,forSegment:i as isize]
        }
        send![&*mode,setTarget:&*d];
        send![&*mode,setAction:sel!(dispatchAction:)];
        send![&*mode,setTag:1isize];
        add(&content, &mode, 1 | 8);
        let filter = view!(NSPopUpButton, rect(758., 578., 134., 32.));
        send![&*filter,setTarget:&*d];
        send![&*filter,setAction:sel!(dispatchAction:)];
        send![&*filter,setTag:2isize];
        add(&content, &filter, 1 | 8);
        let a: Allocated<Obj> = msg_send![class!(NSPopUpButton), alloc];
        let bar = obj![a,initWithFrame:rect(896.,578.,49.,32.),pullsDown:true];
        send![&*bar,addItemWithTitle:&*ns("")];
        let first = obj![&*bar,itemAtIndex:0isize];
        send![&*first,setImage:&*symbol("slider.horizontal.3")];
        send![&*bar,setToolTip:&*ns(tr!(SearchOptions))];
        add(&content, &bar, 1 | 8);
        let scroll = view!(NSScrollView, rect(0., 35., 960., 526.));
        send![&*scroll,setHasVerticalScroller:true];
        send![&*scroll,setHasHorizontalScroller:true];
        send![&*scroll,setAutohidesScrollers:true];
        let table = result_table(rect(0., 0., 960., 526.));
        send![&*table,setUsesAlternatingRowBackgroundColors:true];
        send![&*table,setAllowsMultipleSelection:true];
        send![&*table,setAllowsColumnReordering:true];
        send![&*table,setAllowsColumnResizing:true];
        send![&*table,setIntercellSpacing:NSSize::new(10.,1.)];
        send![&*table,setStyle:2isize];
        send![&*table,setColumnAutoresizingStyle:1usize];
        send![&*table,setAllowsTypeSelect:false];
        send![&*table,setDraggingSourceOperationMask:1usize,forLocal:false];
        let mut columns = Vec::new();
        for (idx, (key, name, w, _)) in COLUMNS.iter().enumerate() {
            let a: Allocated<Obj> = msg_send![class!(NSTableColumn), alloc];
            let col = obj![a,initWithIdentifier:&*ns(key)];
            title(&col, all_locale::text(*name));
            send![&*col,setMinWidth:if idx<2{110f64}else{65f64}];
            let width = if idx == 2 && prefs.exact_bytes { 166. } else { *w };
            send![&*col,setWidth:width];
            send![&*col,setResizingMask:if idx<2{3usize}else{2usize}];
            if idx == 2 {
                send![&*obj![&*col,headerCell],setAlignment:2isize]
            }
            send![&*col,setHidden:prefs.columns.iter().any(|x|x==*key)];
            send![&*table,addTableColumn:&*col];
            columns.push(col)
        }
        send![&*scroll,setDocumentView:&*table];
        add(&content, &scroll, 2 | 16);
        let empty = label(tr!(LoadingIndex), rect(40., 286., 880., 24.), 14., true);
        send![&*empty,setAlignment:1isize];
        add(&content, &empty, 2 | 8 | 32);
        let progress = view!(NSProgressIndicator, rect(14., 9., 16., 16.));
        send![&*progress,setStyle:1usize];
        send![&*progress,setControlSize:1isize];
        send![&*progress,setDisplayedWhenStopped:false];
        send![&*progress,startAnimation:NIL];
        add(&content, &progress, 0);
        let stat = label(tr!(GettingReady), rect(37., 8., 516., 18.), 12., true);
        add(&content, &stat, 2);
        let more = button(tr!(More), "", rect(561., 3., 149., 28.), 38, &d);
        send![&*more,setHidden:true];
        add(&content, &more, 1);
        let scope = button(tr!(Scope), "folder", rect(720., 3., 225., 28.), 3, &d);
        send![&*scope,setBordered:false];
        send![&*scope,setAlignment:2isize];
        send![&*scope,setFont:&*obj![class!(NSFont),systemFontOfSize:12f64]];
        send![&*obj![&*scope,cell],setLineBreakMode:5isize];
        add(&content, &scope, 1);
        let u = Ui {
            window,
            table,
            field,
            mode,
            filter,
            bar,
            stat,
            scope,
            empty,
            progress,
            more,
            columns,
            status_item: Default::default(),
            shortcut: Default::default(),
            preview: RefCell::new(None),
            prefs: RefCell::new(prefs),
            data,
            cx,
            rows: RefCell::new(Arc::new(Results::default())),
            job: RefCell::new(None),
            job_time: Cell::new(Instant::now()),
            cancel: RefCell::new(Cancel::default()),
            tasks,
            answers,
            seq: Cell::new(0),
            busy: Cell::new(false),
            offline: RefCell::new(req.offline),
            epoch,
            warm,
            seen: Cell::new(0),
            ready: Cell::new(false),
            last_status: Cell::new(Instant::now()),
            last_edit: Cell::new(Instant::now()),
            limit: Cell::new(1000),
            test,
            gallery,
            step: Cell::new(0),
            started: Instant::now(),
            restore: RefCell::new(vec![]),
            forward: RefCell::new(vec![]),
            menu_items: RefCell::new(vec![]),
            history_menu: menu(tr!(History)),
            bookmark_menu: menu(tr!(Bookmarks)),
            previewing: Cell::new(false),
            last_query: RefCell::new(String::new()),
            initializing: Cell::new(true),
        };
        let _ = d.ivars().set(Box::new(u));
        let u = d.ui();
        ACTIVE.with(|cell| {
            let _ = cell.set(d.clone());
        });
        send![&*app,setDelegate:&*d];
        if test_mode {
            let mut p = u.prefs.borrow_mut();
            p.menu_bar = false;
            p.shortcut = false;
            p.floating = false;
            p.exact_bytes = false;
            p.zoom = 0;
            p.dense = false;
        }
        u.menus(&d);
        u.localize_controls();
        u.controls();
        if let Err(e) = u.apply_window_preferences(&d) {
            set(&u.stat, &e);
            eprintln!("{e}")
        }
        send![&*u.table,setDelegate:&*d];
        send![&*u.table,setDataSource:&*d];
        send![&*u.table,setTarget:&*d];
        send![&*u.table,setDoubleAction:sel!(openResult:)];
        send![&*u.field,setDelegate:&*d];
        send![&*u.window,setDelegate:&*d];
        send![&*u.window,setInitialFirstResponder:&*u.field];
        send![&*u.window, center];
        if test_mode {
            // Exercise the real AppKit controls without taking focus, clicks,
            // or composition events from the person using this Mac.
            send![&*u.window,setIgnoresMouseEvents:true];
            send![&*u.window,setAlphaValue:0.0f64];
            send![&*u.window,orderWindow:-1isize,relativeTo:0isize];
        } else {
            send![&*u.window,makeKeyAndOrderFront:NIL];
            let _: bool = msg_send![&*u.window,makeFirstResponder:&*u.field];
            send![&*app,activateIgnoringOtherApps:true]
        }
        u.initializing.set(false);
        let _timer = obj![class!(NSTimer),scheduledTimerWithTimeInterval:0.025f64,target:&*d,selector:sel!(updateAll:),userInfo:NIL,repeats:true];
        send![&*app, run];
    }
    Ok(())
}
impl Ui {
    fn resident(&self) -> bool {
        self.status_item.borrow().is_some() || self.shortcut.borrow().is_some()
    }
    unsafe fn unregister(&self) {
        self.shortcut.borrow_mut().take();
        if let Some(item) = self.status_item.borrow_mut().take() {
            let bar = obj![class!(NSStatusBar), systemStatusBar];
            send![&*bar,removeStatusItem:&*item]
        }
    }
    unsafe fn raise_window(&self) {
        if self.test.is_some() {
            send![&*self.window,orderWindow:-1isize,relativeTo:0isize];
            return;
        }
        send![&*app(),activateIgnoringOtherApps:true];
        send![&*self.window,makeKeyAndOrderFront:NIL];
        let _: bool = msg_send![&*self.window,makeFirstResponder:&*self.field];
        send![&*self.field,selectText:NIL];
    }
    unsafe fn apply_window_preferences(&self, d: &Controller) -> Result<(), String> {
        let (floating, status, key) = {
            let p = self.prefs.borrow();
            (p.floating, p.menu_bar, p.shortcut)
        };
        send![&*self.window,setLevel:if floating{3isize}else{0isize}];
        if status != self.status_item.borrow().is_some() {
            let bar = obj![class!(NSStatusBar), systemStatusBar];
            if status {
                let item = obj![&*bar,statusItemWithLength:-2f64];
                let button = obj![&*item, button];
                send![&*button,setImage:&*symbol("magnifyingglass")];
                send![&*button,setToolTip:&*ns(tr!(OpenAll))];
                send![&*button,setTag:57isize];
                send![&*button,setTarget:d];
                send![&*button,setAction:sel!(dispatchAction:)];
                self.status_item.replace(Some(item));
            } else if let Some(item) = self.status_item.borrow_mut().take() {
                send![&*bar,removeStatusItem:&*item]
            }
        }
        if key != self.shortcut.borrow().is_some() {
            if key {
                match crate::hotkey::Registration::register() {
                    Ok(entry) => {
                        self.shortcut.replace(Some(entry));
                    }
                    Err(e) => {
                        self.prefs.borrow_mut().shortcut = false;
                        self.sync_checks();
                        return Err(e);
                    }
                }
            } else {
                self.shortcut.borrow_mut().take();
            }
        }
        self.sync_checks();
        Ok(())
    }
    unsafe fn controls(&self) {
        self.initializing.set(true);
        let p = self.prefs.borrow();
        let index = match p.options.mode {
            Mode::Exact => 0isize,
            Mode::Fuzzy => 1,
            Mode::Content => 2,
        };
        send![&*self.mode,setSelectedSegment:index];
        send![&*self.filter, removeAllItems];
        send![&*self.filter,addItemWithTitle:&*ns(tr!(AllTypes))];
        let mut selected = 0isize;
        for (i, (key, _, _)) in TYPES.iter().enumerate() {
            send![&*self.filter,addItemWithTitle:&*ns(all_locale::text(CATEGORY_KEYS[i]))];
            if *key == p.options.filter {
                selected = i as isize + 1
            }
        }
        for (i, key) in p.filters.keys().enumerate() {
            send![&*self.filter,addItemWithTitle:&*ns(&format!("· {key}"))];
            if *key == p.options.filter {
                selected = (TYPES.len() + i + 1) as isize
            }
        }
        send![&*self.filter,selectItemAtIndex:selected];
        drop(p);
        self.sync_checks();
        self.initializing.set(false)
    }
    unsafe fn cell(&self, col: &Obj, i: usize) -> Option<Id> {
        let r = self.rows.borrow().row(i)?;
        let id: Retained<NSString> = msg_send![col, identifier];
        let key = id.to_string();
        let w: f64 = msg_send![col, width];
        let h: f64 = msg_send![&*self.table, rowHeight];
        let zoom = f64::from(self.prefs.borrow().zoom.clamp(-2, 6));
        let reuse = ns(&format!("{key}-{zoom}"));
        let cell: Option<Id> = msg_send![&*self.table,makeViewWithIdentifier:&*reuse,owner:NIL];
        let cell = cell.unwrap_or_else(|| {
            let cell = view!(NSTableCellView, rect(0., 0., w, h));
            send![&*cell,setIdentifier:&*reuse];
            let inset = if key == "name" { 25. } else { 0. };
            let line = 18. + zoom;
            let tf = label(
                "",
                rect(inset, (h - line) / 2., (w - inset).max(16.), line),
                (if key == "name" { 13. } else { 12. }) + zoom,
                key != "name",
            );
            send![&*tf,setLineBreakMode:if key=="parent"{5isize}else{4isize}];
            if key == "size" {
                send![&*tf,setAlignment:2isize]
            }
            add(&cell, &tf, 2 | 8 | 32);
            send![&*cell,setTextField:&*tf];
            if key == "name" {
                let image = view!(NSImageView, rect(2., (h - 17.) / 2., 17., 17.));
                send![&*image,setImageScaling:3usize];
                add(&cell, &image, 8 | 32);
                send![&*cell,setImageView:&*image]
            }
            cell
        });
        let text = match key.as_str() {
            "name" => {
                let (icon, blue) = icon(&r);
                let view = obj![&*cell, imageView];
                send![&*view,setImage:&*symbol(icon)];
                let color = if blue {
                    obj![class!(NSColor), systemBlueColor]
                } else {
                    obj![class!(NSColor), secondaryLabelColor]
                };
                send![&*view,setContentTintColor:&*color];
                r.name().to_string()
            }
            "parent" => {
                if r.detail.is_empty() {
                    r.dir().into()
                } else if r.line > 0 {
                    format!("{}  ·  {}", r.line, r.detail)
                } else {
                    format!("{}   ·   {}", r.detail, r.dir())
                }
            }
            "size" => {
                let label =
                    if self.prefs.borrow().exact_bytes { dates::format_bytes(r.size) } else { dates::size(r.size) };
                if r.partial && !r.source.is_empty() {
                    if r.size == 0 { "—".into() } else { format!("≈ {label}") }
                } else if r.partial {
                    format!("≥ {label}")
                } else {
                    label
                }
            }
            "time" => dates::format(r.modified),
            "created" => {
                let mut v = r.clone();
                v.stat();
                dates::format(v.created)
            }
            "type" => {
                if r.folder() {
                    tr!(Folder).into()
                } else {
                    ext(r.name()).to_uppercase()
                }
            }
            "runs" => self.prefs.borrow().runs.get(&r.path).map_or("0".into(), |v| v.count.to_string()),
            "last" => self.prefs.borrow().runs.get(&r.path).map_or("—".into(), |v| dates::format(v.last)),
            _ => return None,
        };
        set(&*obj![&*cell, textField], &text);
        send![&*cell,setToolTip:&*ns(&if r.partial&&!r.source.is_empty(){format!("{}\n{}",r.path,tr!(OfflineEstimate))}else if r.partial{tr!(PartialDetail,r.path)}else if r.detail.is_empty(){tr!(BytesDetail,r.path,r.size)}else{format!("{}\n{}",r.path,r.detail)})];
        Some(cell)
    }
    unsafe fn submit(&self) {
        if !self.ready.get() && self.offline.borrow().is_none() {
            return;
        }
        let seq = self.seq.get() + 1;
        self.seq.set(seq);
        let p = self.prefs.borrow();
        let cancel = self.cancel.borrow().next();
        self.cancel.replace(cancel.clone());
        let q = value(&self.field);
        if *self.last_query.borrow() != q {
            self.last_query.replace(q.clone());
            self.limit.set(1000);
        }
        let fuzzy = p.options.mode != Mode::Exact;
        let routed = q
            .split_whitespace()
            .any(|s| ["grep:", "git:", "sym:", "symbol:", "!git:"].iter().any(|k| s.starts_with(k)));
        let req = Request {
            query: q,
            opt: p.options.clone(),
            filters: p.filters.clone(),
            runs: Arc::new(p.runs.clone()),
            cancel,
            offline: self.offline.borrow().clone(),
            max: if fuzzy || routed { self.limit.get() } else { 0 },
        };
        self.busy.set(true);
        let _ = self.tasks.send((seq, req));
    }
    unsafe fn sort(&self, by: Sort) {
        let mut p = self.prefs.borrow_mut();
        let o = &mut p.options;
        o.reverse = if o.sort == by {
            !o.reverse
        } else {
            matches!(by, Sort::Modified | Sort::Size | Sort::Runs | Sort::Created | Sort::LastRun)
        };
        o.sort = by;
        drop(p);
        self.sync_checks();
        self.submit()
    }
    unsafe fn focus_row(&self, first: bool) -> bool {
        let len = self.rows.borrow().len();
        if len == 0 || self.busy.get() {
            return false;
        }
        let i: usize = if first { 0 } else { len - 1 };
        let indexes = obj![class!(NSIndexSet),indexSetWithIndex:i];
        let _: bool = msg_send![&*self.window,makeFirstResponder:&*self.table];
        send![&*self.table,selectRowIndexes:&*indexes,byExtendingSelection:false];
        send![&*self.table,scrollRowToVisible:i as isize];
        true
    }
    unsafe fn selected(&self) -> Vec<usize> {
        let ids = obj![&*self.table, selectedRowIndexes];
        let mut i: usize = msg_send![&*ids, firstIndex];
        let n = self.rows.borrow().len();
        let mut indices = vec![];
        while i < n {
            indices.push(i);
            i = msg_send![&*ids,indexGreaterThanIndex:i]
        }
        indices
    }
    unsafe fn selection_changed(&self) {
        let n: isize = msg_send![&*self.table, numberOfSelectedRows];
        if n > 0 {
            let sel: isize = msg_send![&*self.table, selectedRow];
            if let Some(r) = self.rows.borrow().row(sel as usize) {
                if self.previewing.get() {
                    let visible = self.preview.borrow().as_ref().is_some_and(|(win, _)| {
                        let v: bool = msg_send![&**win, isVisible];
                        v
                    });
                    self.previewing.set(visible);
                    if visible {
                        self.show_preview(&r)
                    }
                }
                if n == 1 {
                    set(&self.stat, &r.path)
                } else {
                    set(&self.stat, &tr!(Selected, n, self.rows.borrow().len()))
                }
            }
        } else if self.ready.get() {
            self.status()
        }
    }
    unsafe fn status(&self) {
        let res = self.rows.borrow();
        let count = res.len();
        let p = self.prefs.borrow();
        let o = &p.options;
        let mut tags = vec![];
        for (on, name) in [
            (o.case && o.mode != Mode::Fuzzy, "Aa"),
            (o.path && o.mode == Mode::Exact, tr!(PathTag)),
            (o.word && o.mode != Mode::Fuzzy, tr!(WordTag)),
            (o.regex && o.mode != Mode::Fuzzy, tr!(RegexTag)),
            (o.accents && o.mode == Mode::Exact, tr!(AccentTag)),
            (o.hide_hidden, tr!(VisibleTag)),
            (p.private, tr!(PauseHistory)),
        ] {
            if on {
                tags.push(name)
            }
        }
        let text = tr!(
            ResultCount,
            count,
            if res.more { "+" } else { "" },
            format_args!("{:.2}", res.micros as f64 / 1000.),
            res.source,
            tags.join("  ")
        );
        set(&self.stat, &text)
    }
    unsafe fn deliver(&self) {
        while let Ok((id, result)) = self.answers.try_recv() {
            if id != self.seq.get() {
                continue;
            }
            self.busy.set(false);
            send![&*self.progress,stopAnimation:NIL];
            match result {
                Err(e) => {
                    self.rows.replace(Arc::new(Results::default()));
                    send![&*self.table, reloadData];
                    set(&self.stat, tr!(InvalidQuery));
                    set(&self.empty, &e);
                    send![&*self.empty,setHidden:false];
                    send![&*self.more,setHidden:true]
                }
                Ok(res) => {
                    let empty = res.is_empty();
                    let more = res.more;
                    let selected = self.selected();
                    let prev =
                        if selected.len() == 1 { self.rows.borrow().row(selected[0]).map(|r| r.path) } else { None };
                    let restore = prev.filter(|_| self.last_edit.get().elapsed() > Duration::from_millis(350));
                    self.rows.replace(Arc::new(res));
                    send![&*self.table,deselectAll:NIL];
                    send![&*self.table, reloadData];
                    if let Some(path) = restore {
                        let r = self.rows.borrow();
                        if let Some(i) = r.ids.iter().take(10000).position(|id| r.catalog.path(id) == path) {
                            let indices = obj![class!(NSIndexSet),indexSetWithIndex:i];
                            send![&*self.table,selectRowIndexes:&*indices,byExtendingSelection:false]
                        }
                    } else if !empty {
                        send![&*self.table,scrollRowToVisible:0isize]
                    }
                    let waiting = !self.prefs.borrow().roots.is_empty()
                        && fsearch::volumes::current().is_empty()
                        && self.offline.borrow().is_none();
                    set(
                        &self.empty,
                        if waiting {
                            tr!(OfflineHint)
                        } else if !fsearch::volumes::busy().is_empty() && self.offline.borrow().is_none() {
                            tr!(UpdatingHint)
                        } else if value(&self.field).is_empty() && self.prefs.borrow().options.mode == Mode::Content {
                            tr!(ContentEmpty)
                        } else if value(&self.field).is_empty() {
                            tr!(ScopeEmpty)
                        } else {
                            tr!(NoMatches)
                        },
                    );
                    send![&*self.empty,setHidden:!empty];
                    send![&*self.more,setHidden:!more];
                    self.status();
                    self.update_scope(&self.prefs.borrow());
                }
            }
        }
    }
    unsafe fn begin_job(&self, job: ListJob) {
        set(&self.stat, &job.status());
        self.job.replace(Some(job));
        self.job_time.set(Instant::now());
        self.sync_checks()
    }
    unsafe fn update_job(&self) {
        {
            let current = self.job.borrow();
            let Some(job) = current.as_ref() else { return };
            if !job.finished() {
                if self.job_time.get().elapsed() >= Duration::from_millis(160) {
                    set(&self.stat, &job.status());
                    self.job_time.set(Instant::now())
                }
                return;
            }
        }
        let Some(job) = self.job.take() else { return };
        self.sync_checks();
        match job.finish() {
            Ok(Outcome::Opened(rows)) => {
                self.offline.replace(Some(rows));
                self.set_query("")
            }
            Ok(Outcome::Saved(n, path)) => set(&self.stat, &tr!(Exported, n, path.display())),
            Ok(Outcome::Cancelled) => set(&self.stat, tr!(ListCancelled)),
            Err(e) => {
                set(&self.stat, tr!(ListFailed));
                if self.test.is_some() {
                    eprintln!("{e}");
                    std::process::exit(25)
                }
                alert(tr!(ListFailed), &e, tr!(Ok));
            }
        }
    }
    unsafe fn tick(&self, d: &Controller, timer: &Obj) {
        if !self.ready.get() {
            let s = self.cx.engine.status();
            if s.ready || self.offline.borrow().is_some() {
                self.ready.set(true);
                self.submit();
                let _ = self.warm.try_send(());
            } else if self.last_status.get().elapsed() > Duration::from_millis(250) {
                self.last_status.set(Instant::now());
                let n = fsearch::walk::LISTED.load(Ordering::Relaxed);
                set(&self.stat, &tr!(IndexProgress, n))
            }
        }
        self.deliver();
        self.update_job();
        if self.busy.get() && self.last_edit.get().elapsed() > Duration::from_millis(160) {
            send![&*self.progress,startAnimation:NIL]
        }
        if !self.busy.get() && self.ready.get() {
            let epoch = self.epoch.load(Ordering::Relaxed);
            if epoch != self.seen.get()
                && self.offline.borrow().is_none()
                && self.last_status.get().elapsed() > Duration::from_millis(140)
            {
                self.seen.set(epoch);
                self.last_status.set(Instant::now());
                self.submit()
            }
        }
        if self.test.is_some() {
            self.exercise(d)
        }
        if !self.busy.get() && self.ready.get() && self.last_edit.get().elapsed() > Duration::from_secs(2) {
            let date = obj![class!(NSDate),dateWithTimeIntervalSinceNow:0.16f64];
            send![timer,setFireDate:&*date]
        }
    }
}

impl Ui {
    unsafe fn snapshot(&self, file: &Path) {
        let content = obj![&*self.window, contentView];
        let bounds: NSRect = msg_send![&*content, bounds];
        send![&*content, layoutSubtreeIfNeeded];
        send![&*content, displayIfNeeded];
        let bitmap = obj![&*content,bitmapImageRepForCachingDisplayInRect:bounds];
        send![&*content,cacheDisplayInRect:bounds,toBitmapImageRep:&*bitmap];
        let context = obj![class!(NSGraphicsContext),graphicsContextWithBitmapImageRep:&*bitmap];
        send![class!(NSGraphicsContext), saveGraphicsState];
        send![class!(NSGraphicsContext),setCurrentContext:&*context];
        let previous: Option<Id> = msg_send![class!(NSAppearance), currentAppearance];
        let appearance = obj![&*self.window, effectiveAppearance];
        send![class!(NSAppearance),setCurrentAppearance:&*appearance];
        let color = obj![class!(NSColor), windowBackgroundColor];
        send![&*color, setFill];
        let w: isize = msg_send![&*bitmap, pixelsWide];
        let h: isize = msg_send![&*bitmap, pixelsHigh];
        NSRectFillUsingOperation(rect(0., 0., w as f64, h as f64), 6);
        send![class!(NSAppearance),setCurrentAppearance:previous.as_deref()];
        send![class!(NSGraphicsContext), restoreGraphicsState];
        let properties = obj![class!(NSDictionary), dictionary];
        let png = obj![&*bitmap,representationUsingType:4usize,properties:&*properties];
        let ok: bool = msg_send![&*png,writeToFile:&*ns(&file.to_string_lossy()),atomically:true];
        if !ok {
            eprintln!("{}", tr!(CaptureError, file.display()))
        }
    }
    unsafe fn verify_language(&self, expected: Language) {
        assert_eq!(Language::current(), expected);
        assert_eq!(self.prefs.borrow().language, expected);
        let fuzzy: Retained<NSString> = msg_send![&*self.mode,labelForSegment:1isize];
        let filter: Retained<NSString> = msg_send![&*self.filter, titleOfSelectedItem];
        let header: Retained<NSString> = msg_send![&*self.columns[0], title];
        let menu = obj![&*app(), mainMenu];
        let file = obj![&*menu,itemAtIndex:1isize];
        let title: Retained<NSString> = msg_send![&*file, title];
        assert_eq!(title.to_string(), expected.text(Key::File));
        assert!(header.to_string().starts_with(expected.text(Key::Name)));
        assert_eq!(fuzzy.to_string(), expected.text(Key::Fuzzy));
        assert_eq!(filter.to_string(), expected.text(Key::AllTypes));
        let field: NSRect = msg_send![&*self.field, frame];
        let mode: NSRect = msg_send![&*self.mode, frame];
        assert!(field.origin.x + field.size.width <= mode.origin.x, "overlap in {}", expected.code());
        eprintln!("Verified {}", expected.code());
    }
    unsafe fn exercise(&self, d: &Controller) {
        let Some(dir) = &self.test else { return };
        if self.started.elapsed() > Duration::from_secs(40) {
            eprintln!("UI test timeout");
            std::process::exit(2)
        }
        if !self.ready.get()
            || self.busy.get()
            || self.job.borrow().is_some()
            || self.started.elapsed() < Duration::from_millis(600)
        {
            return;
        }
        let n = self.step.get();
        self.step.set(n + 1);
        let count = self.rows.borrow().len();
        eprintln!("UI step {n}: {count} rows");
        if self.gallery {
            // A real AppKit rendering of a public, synthetic offline file list.
            // An unexpected live result must never end up in a gallery capture.
            assert!(self.offline.borrow().is_some());
            if count != 20 || value(&self.field) != "atlas" {
                eprintln!("Gallery input mismatch. Use the bundled Example.json and the search term atlas.");
                std::process::exit(24);
            }
            assert!(self.rows.borrow().rows().all(|r| r.path.starts_with("/Example/")));
            let appearance = |name: &str| {
                let appearance = obj![class!(NSAppearance),appearanceNamed:&*ns(name)];
                send![&*self.window,setAppearance:&*appearance];
            };
            let lang = Language::current();
            match n {
                0 => {
                    send![&*self.window,setContentSize:NSSize::new(960.,604.)];
                    appearance("NSAppearanceNameAqua");
                }
                1 => {
                    self.verify_language(lang);
                    self.snapshot(&dir.join(format!("{}-light.png", lang.code())));
                    appearance("NSAppearanceNameDarkAqua")
                }
                2 => {
                    self.snapshot(&dir.join(format!("{}-dark.png", lang.code())));
                    eprintln!("PASS GALLERY {}", lang.code());
                    send![&*app(),terminate:NIL]
                }
                _ => {}
            }
            return;
        }
        match n {
            0 => {
                let folders = self.rows.borrow().rows().filter(|r| r.folder() && r.size > 0 && !r.partial).count();
                if folders < 2 {
                    eprintln!("expected nonzero directory totals");
                    std::process::exit(14)
                }
                self.snapshot(&dir.join("window.png"));
                set(&self.field, "ext:rs");
                self.submit()
            }
            1 => {
                if count == 0 {
                    std::process::exit(10)
                }
                self.sort(Sort::Size)
            }
            2 => {
                self.focus_row(true);
                self.snapshot(&dir.join("sorted.png"));
                self.action(41, d);
                set(&self.field, "mian.rs");
                self.submit()
            }
            3 => {
                if count == 0 {
                    std::process::exit(11)
                }
                self.action(40, d);
                set(&self.field, "<预算|报告>");
                self.submit()
            }
            4 => {
                if count == 0 {
                    std::process::exit(12)
                }
                self.snapshot(&dir.join("unicode.png"));
                set(&self.field, "ext:rs content:AllFixture");
                self.submit()
            }
            5 => {
                if count == 0 {
                    std::process::exit(13)
                }
                self.snapshot(&dir.join("content.png"));
                self.action(32, d)
            }
            6 => {
                send![&*self.window,setContentSize:NSSize::new(738.,420.)];
            }
            7 => {
                self.snapshot(&dir.join("narrow.png"));
                self.focus_row(true);
                self.action(12, d)
            }
            8 => {
                self.action(12, d);
                self.action(52, d);
                self.action(45, d)
            }
            9 => {
                self.action(52, d);
                self.action(32, d)
            }
            10 => {
                for i in 0..96 {
                    let q = match i % 6 {
                        0 => "预算",
                        1 => "regex:^abc",
                        2 => "folder: size:>0",
                        3 => "ext:rs",
                        4 => "报告",
                        _ => "不存在的临时文件",
                    };
                    set(&self.field, q);
                    self.submit();
                }
                set(&self.field, "ext:rs content:AllFixture");
                self.submit();
            }
            11 => {
                if count == 0
                    || !self
                        .rows
                        .borrow()
                        .rows()
                        .all(|row| row.name().ends_with(".rs") && row.detail.contains("AllFixture"))
                {
                    eprintln!("last query did not win");
                    std::process::exit(15)
                }
                set(&self.field, "");
                self.submit()
            }
            12 => {
                self.action(54, d);
                let level: isize = msg_send![&*self.window, level];
                if level != 3 {
                    eprintln!("floating window not active");
                    std::process::exit(16)
                }
                self.action(54, d);
                self.action(55, d);
                send![&*self.window,performClose:NIL];
                let visible: bool = msg_send![&*self.window, isVisible];
                if visible {
                    eprintln!("resident close did not hide the window");
                    std::process::exit(17)
                }
                self.action(57, d);
            }
            13 => {
                let visible: bool = msg_send![&*self.window, isVisible];
                if !visible {
                    eprintln!("reopen failed");
                    std::process::exit(18)
                }
                self.action(55, d);
                self.action(58, d);
                self.action(78, d);
            }
            14 => {
                let h: f64 = msg_send![&*self.table, rowHeight];
                let value_col = &*self.columns[2];
                let Some(cell) = self.cell(value_col, 0) else { std::process::exit(20) };
                let text = value(&*obj![&*cell, textField]);
                if !text.ends_with(&dates::format_bytes(0)[1..]) || h <= 27.0 {
                    eprintln!("zoom / exact byte display failed: {text} {h}");
                    std::process::exit(19)
                }
                self.snapshot(&dir.join("bytes.png"));
                self.action(58, d);
                self.action(80, d);
            }
            15 => {
                self.begin_job(ListJob::export(dir.join("导出.csv"), self.rows.borrow().clone(), None).unwrap());
                // Search can advance to a different result set while the worker
                // continues exporting exactly what was visible at invocation.
                set(&self.field, "ext:rs");
                self.submit();
            }
            16 => {
                assert_eq!(count, 5);
                let path = dir.join("导出.csv");
                let saved = all_search::lists::load(&path).unwrap();
                assert_eq!(saved.len(), 9);
                assert!(saved.iter().all(|x| x.created > 0));
                assert!(saved.iter().filter(|x| x.folder()).all(|x| x.size > 0));
                self.begin_job(ListJob::open(path).unwrap());
            }
            17 => {
                assert_eq!(count, 9);
                assert!(self.offline.borrow().is_some());
                assert!(self.rows.borrow().rows().all(|r| !r.source.is_empty()));
                self.begin_job(
                    ListJob::export(dir.join("选择.jsonl"), self.rows.borrow().clone(), Some(vec![1, 3, 5])).unwrap(),
                );
            }
            18 => {
                let saved = all_search::lists::load(&dir.join("选择.jsonl")).unwrap();
                assert_eq!(saved.len(), 3);
                for (i, j) in [1, 3, 5].into_iter().enumerate() {
                    assert_eq!(saved[i].path, self.rows.borrow().row(j).unwrap().path);
                }
                self.action(24, d)
            }
            19 => {
                assert!(self.offline.borrow().is_none());
                assert_eq!(count, 9);
                self.action(LANGUAGE_TAG + 1, d);
            }
            20..=29 => {
                assert_eq!(count, 9);
                let lang = LANGUAGES[(n - 19) % LANGUAGES.len()];
                self.verify_language(lang);
                assert_eq!(Prefs::load(&self.data).unwrap().language, lang);
                self.snapshot(&dir.join(format!("narrow-{}.png", lang.code())));
                if n < 29 {
                    self.action(LANGUAGE_TAG + ((n - 18) % LANGUAGES.len()) as isize, d);
                    return;
                }
                self.persist();
                eprintln!("PASS GUI");
                send![&*app(),terminate:NIL]
            }
            _ => {}
        }
    }
}

impl Ui {
    unsafe fn persist(&self) {
        // A temporary "within" applies only to this window. A bookmark
        // or user-selected start page can still explicitly retain it.
        let prefs = self.prefs.borrow();
        let result = if prefs.options.within.is_some() {
            let mut saved = prefs.clone();
            saved.options.within = None;
            saved.save(&self.data)
        } else {
            prefs.save(&self.data)
        };
        if let Err(e) = result {
            set(&self.stat, &tr!(SettingsNotSaved, e))
        }
    }
    unsafe fn now(&self) -> Bookmark {
        let q = value(&self.field);
        Bookmark { name: q.clone(), query: q, options: self.prefs.borrow().options.clone() }
    }
    unsafe fn remember(&self) {
        let query = value(&self.field);
        self.prefs.borrow_mut().remember(&query)
    }
    unsafe fn restore(&self, b: Bookmark) {
        self.prefs.borrow_mut().options = b.options;
        set(&self.field, &b.query);
        self.controls();
        self.submit()
    }
    unsafe fn visit(&self, b: Bookmark) {
        self.remember();
        self.restore.borrow_mut().push(self.now());
        self.forward.borrow_mut().clear();
        self.restore(b)
    }
    unsafe fn set_query(&self, q: &str) {
        self.visit(Bookmark { query: q.into(), ..Default::default() });
    }
    unsafe fn show_preview(&self, r: &Row) {
        if !self.access(r) {
            return;
        }
        let mut p = self.preview.borrow_mut();
        if p.is_none() {
            let a: Allocated<Obj> = msg_send![class!(NSPanel), alloc];
            let panel = obj![a,initWithContentRect:rect(0.,0.,690.,534.),styleMask:11usize,backing:2usize,defer:false];
            send![&*panel,setReleasedWhenClosed:false];
            send![&*panel,setFloatingPanel:true];
            let ql = view!(QLPreviewView, rect(0., 0., 690., 534.));
            send![&*ql,setAutostarts:false];
            send![&*ql,setAutoresizingMask:18usize];
            send![&*panel,setContentView:&*ql];
            send![&*panel, center];
            *p = Some((panel, ql))
        }
        let (panel, ql) = p.as_ref().unwrap();
        title(panel, r.name());
        send![&**ql,setPreviewItem:&*url(&r.path)];
        send![&**panel,orderFront:NIL];
        self.previewing.set(true)
    }
    fn access(&self, r: &Row) -> bool {
        r.source.is_empty()
            && r.path.starts_with('/')
            && config_path(&r.path, &self.prefs.borrow())
            && fs::symlink_metadata(&r.path).is_ok()
    }
    unsafe fn selection(&self, require: bool) -> Vec<Row> {
        let selected = self.selected();
        let list = self.rows.borrow();
        let rows = selected.into_iter().filter_map(|i| list.row(i)).collect::<Vec<_>>();
        if rows.is_empty() {
            set(&self.stat, tr!(SelectFirst))
        } else if require && rows.iter().any(|r| !self.access(r)) {
            set(&self.stat, tr!(FileUnavailable));
            return vec![];
        }
        rows
    }
    unsafe fn file_action(&self, tag: isize) -> Result<(), String> {
        let rows = self.selection(!matches!(tag, 14 | 15 | 28));
        let Some(first) = rows.first() else { return Ok(()) };
        if matches!(tag, 10..=12) {
            self.remember();
            if rows.len() > 8 && tag == 10 && !alert(tr!(OpenMultiple), &tr!(OpenCount, rows.len()), tr!(OpenAllItems))
            {
                return Ok(());
            }
        }
        match tag {
            10 => {
                let ws = obj![class!(NSWorkspace), sharedWorkspace];
                for r in rows {
                    let ok: bool = msg_send![&*ws,openURL:&*url(&r.path)];
                    if !ok {
                        return Err(tr!(CannotOpen, r.path));
                    }
                    if !self.prefs.borrow().private {
                        self.prefs.borrow_mut().record(&r.path);
                        self.cx.opened(Path::new(&r.path))
                    }
                }
                self.persist()
            }
            11 | 16 => {
                let urls = obj![class!(NSMutableArray), array];
                for r in &rows {
                    send![&*urls,addObject:&*url(&r.path)]
                }
                if tag == 11 {
                    send![&*obj![class!(NSWorkspace),sharedWorkspace],activateFileViewerSelectingURLs:&*urls]
                } else {
                    let board = obj![class!(NSPasteboard), generalPasteboard];
                    let _: isize = msg_send![&*board, clearContents];
                    let _: bool = msg_send![&*board,writeObjects:&*urls];
                    set(&self.stat, &tr!(CopiedItems, rows.len()))
                }
            }
            12 => {
                if let Some((win, _)) = self.preview.borrow().as_ref() {
                    let visible: bool = msg_send![&**win, isVisible];
                    if visible {
                        send![&**win,orderOut:NIL];
                        self.previewing.set(false);
                        return Ok(());
                    }
                }
                self.show_preview(first);
            }
            13 => {
                let mut r = first.clone();
                r.stat();
                let info = tr!(
                    InfoDetails,
                    r.path,
                    if r.partial { tr!(AtLeast, r.size) } else { r.size.to_string() },
                    dates::format(r.created),
                    dates::format(r.modified),
                    dates::format(r.accessed),
                    self.prefs.borrow().runs.get(&r.path).map_or(0, |v| v.count)
                );
                alert(r.name(), &info, tr!(Ok));
            }
            14 | 15 | 28 => {
                let text = rows
                    .iter()
                    .map(|r| match tag {
                        15 => r.name(),
                        28 => r.dir(),
                        _ => &r.path,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let board = obj![class!(NSPasteboard), generalPasteboard];
                let _: isize = msg_send![&*board, clearContents];
                let _: bool = msg_send![&*board,setString:&*ns(&text),forType:&*ns("public.utf8-plain-text")];
                set(&self.stat, &tr!(CopiedCount, rows.len()))
            }
            17 | 18 | 20 => {
                let dest = if tag == 20 {
                    let names = rows.iter().take(5).map(|r| r.name()).collect::<Vec<_>>().join("\n");
                    if !alert(&tr!(TrashConfirm, rows.len()), &names, tr!(MoveToTrash)) {
                        return Ok(());
                    }
                    None
                } else {
                    let Some(dir) = choose(true, false, tr!(ChooseDestination)).pop() else { return Ok(()) };
                    Some(dir)
                };
                let manager = obj![class!(NSFileManager), defaultManager];
                let none = std::ptr::null_mut::<*mut Obj>();
                for (i, r) in rows.iter().enumerate() {
                    let ok: bool = if let Some(dir) = &dest {
                        let dst = dir.join(r.name());
                        if dst.symlink_metadata().is_ok() || dst.starts_with(&r.path) {
                            return Err(tr!(InvalidDestination, dst.display()));
                        }
                        let target = ns(&dst.to_string_lossy());
                        let from = ns(&r.path);
                        if tag == 17 {
                            msg_send![&*manager,copyItemAtPath:&*from,toPath:&*target,error:none]
                        } else {
                            msg_send![&*manager,moveItemAtPath:&*from,toPath:&*target,error:none]
                        }
                    } else {
                        msg_send![&*manager,trashItemAtURL:&*url(&r.path),resultingItemURL:none,error:none]
                    };
                    if !ok {
                        return Err(tr!(ProcessFailed, i, r.path));
                    }
                }
                set(&self.stat, &tr!(Processed, rows.len()));
            }
            19 | 29 => {
                if rows.len() == 1 && tag == 19 {
                    let Some(values) = form(tr!(Rename), first.dir(), &[(tr!(NewName), first.name())], tr!(Rename))
                    else {
                        return Ok(());
                    };
                    let s = &values[0];
                    if !all_search::fileops::valid_name(s) {
                        return Err(tr!(InvalidName).into());
                    }
                    let src = Path::new(&first.path);
                    all_search::fileops::rename_one(src, &src.with_file_name(s))?
                } else {
                    let Some(v) = form(
                        tr!(BatchRename),
                        tr!(ReplaceHint),
                        &[(tr!(Find), "^(.+)$"), (tr!(Replace), "{n}-$1")],
                        tr!(Preview),
                    ) else {
                        return Ok(());
                    };
                    let plan = all_search::fileops::rename_plan(
                        &rows.iter().map(|r| PathBuf::from(&r.path)).collect::<Vec<_>>(),
                        &v[0],
                        &v[1],
                    )?;
                    if plan.is_empty() {
                        return Err(tr!(NoChanges).into());
                    }
                    let preview = plan
                        .iter()
                        .take(10)
                        .map(|(a, b)| {
                            format!(
                                "{}  →  {}",
                                a.file_name().unwrap().to_string_lossy(),
                                b.file_name().unwrap().to_string_lossy()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if alert(&tr!(ConfirmRename, plan.len()), &preview, tr!(Rename)) {
                        all_search::fileops::batch(&plan)?
                    }
                }
            }
            21 => {
                let location = if first.folder() { &first.path } else { first.dir() };
                let mut b = self.now();
                b.options.within = Some(PathBuf::from(location));
                b.query.clear();
                self.visit(b);
                let _: bool = msg_send![&*self.window,makeFirstResponder:&*self.field];
            }
            _ => {}
        }
        Ok(())
    }
    unsafe fn index_config(&self, tag: isize) -> Result<(), String> {
        let mut p = self.prefs.borrow().clone();
        match tag {
            101 | 108 => {
                let s = self.cx.engine.status();
                let selected = scope_details(&p);
                let detail = tr!(
                    StatusDetails,
                    selected,
                    self.cx.snapshot().map_or(0, |catalog| catalog.searchable_len()),
                    dates::size(s.index_bytes as u64),
                    s.content_docs,
                    dates::size(s.content_bytes as u64),
                    s.content_pending,
                    p.exclude.len(),
                    if self.cx.engine.content_ready() { tr!(Ready) } else { tr!(Building) },
                    tr!(PermissionHint)
                );
                if tag == 108 {
                    alert(tr!(StatusTitle), &detail, tr!(Ok));
                    return Ok(());
                }
                if !alert(tr!(SettingsTitle), &detail, tr!(EditScope)) {
                    return Ok(());
                }
                return self.index_config(102);
            }
            102..=104 => {
                let dirs = choose(true, true, if tag == 104 { tr!(ExcludePrompt) } else { tr!(SelectRootsPrompt) });
                if dirs.is_empty() {
                    return Ok(());
                }
                if tag == 104 {
                    p.exclude.extend(dirs)
                } else {
                    if tag == 102 {
                        p.roots.clear()
                    }
                    p.roots = config::adding(&p.roots, &dirs)?;
                }
            }
            115 => {
                p.roots.clear();
                p.options.within = None;
                p.home = None;
            }
            105 => p.exclude.clear(),
            106 => p.generation = p.generation.wrapping_add(1),
            _ => return Ok(()),
        }
        if p.roots.iter().any(|r| r.starts_with(&self.data) || p.exclude.iter().any(|ex| r.starts_with(ex))) {
            return Err(tr!(RootExcluded).into());
        }
        let root = if p.roots.is_empty() {
            tr!(AutoExplanation).to_owned()
        } else {
            p.roots.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")
        };
        if !alert(tr!(RestartConfirm), &tr!(LocationsPrompt, root), tr!(ApplyRestart)) {
            return Ok(());
        }
        p.options.within = None;
        p.save(&self.data)?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        self.prefs.replace(p);
        std::process::Command::new(exe)
            .args(["--data", &self.data.to_string_lossy()])
            .spawn()
            .map_err(|e| e.to_string())?;
        send![&*app(),terminate:NIL];
        Ok(())
    }
}
fn scope_details(p: &Prefs) -> String {
    use std::os::unix::ffi::OsStrExt;
    let active = fsearch::volumes::current();
    if p.roots.is_empty() {
        let mut text = String::from(tr!(AutoLocations));
        for x in active {
            text.push_str(&format!("\n{}", String::from_utf8_lossy(&x.path)))
        }
        return text;
    }
    p.roots
        .iter()
        .map(|p| {
            if active.iter().any(|d| d.path == p.as_os_str().as_bytes()) {
                p.display().to_string()
            } else {
                tr!(OfflineLocation, p.display())
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn config_path(s: &str, p: &Prefs) -> bool {
    let path = Path::new(s);
    all_search::allowed(path)
        && (p.roots.is_empty() || p.roots.iter().any(|root| path.starts_with(root)))
        && !p.exclude.iter().any(|dir| path.starts_with(dir))
}

impl Ui {
    unsafe fn action(&self, tag: isize, d: &Controller) {
        if self.initializing.get() {
            return;
        }
        let res = self.perform(tag, d);
        if let Err(e) = res {
            alert(tr!(ActionFailed), &e, tr!(Ok));
        }
    }
    unsafe fn perform(&self, tag: isize, d: &Controller) -> Result<(), String> {
        if matches!(tag, 23..=26) && self.job.borrow().is_some() {
            set(&self.stat, tr!(TransferBusy));
            return Ok(());
        }
        match tag {
            117 => {
                if let Some(job) = self.job.borrow().as_ref() {
                    job.cancel();
                    set(&self.stat, &job.status())
                }
            }
            1 => {
                let i: isize = msg_send![&*self.mode, selectedSegment];
                return self.perform(i + 40, d);
            }
            2 => {
                let idx: isize = msg_send![&*self.filter, indexOfSelectedItem];
                let mut p = self.prefs.borrow_mut();
                p.options.filter = if idx <= 0 {
                    String::new()
                } else if idx as usize <= TYPES.len() {
                    TYPES[idx as usize - 1].0.into()
                } else {
                    p.filters.keys().nth(idx as usize - TYPES.len() - 1).cloned().unwrap_or_default()
                };
                drop(p);
                self.submit()
            }
            3 => {
                if self.offline.borrow().is_some() {
                    return self.perform(24, d);
                }
                if self.prefs.borrow().options.within.is_some() {
                    return self.perform(33, d);
                }
                return self.perform(101, d);
            }
            10..=21 | 28 | 29 => {
                if self.busy.get() {
                    set(&self.stat, tr!(Refreshing));
                    return Ok(());
                }
                self.file_action(tag)?;
                self.rebuild_menus(d);
                return Ok(());
            }
            22 => {
                std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                    .arg("--data")
                    .arg(&self.data)
                    .spawn()
                    .map_err(|e| e.to_string())?;
            }
            23 => {
                let Some(path) = choose(false, false, tr!(OpenPrompt)).pop() else {
                    return Ok(());
                };
                self.begin_job(ListJob::open(path)?)
            }
            24 => {
                self.offline.replace(None);
                self.controls();
                self.submit()
            }
            25 | 26 => {
                if self.busy.get() {
                    set(&self.stat, tr!(Refreshing));
                    return Ok(());
                }
                let selected = (tag == 26).then(|| self.selected());
                if selected.as_ref().is_some_and(Vec::is_empty) {
                    return Err(tr!(SelectExport).into());
                }
                let snapshot = self.rows.borrow().clone();
                let Some(path) = save_url() else { return Ok(()) };
                self.begin_job(ListJob::export(path, snapshot, selected)?)
            }
            27 => {
                let idx = obj![class!(NSMutableIndexSet), indexSet];
                let n = self.rows.borrow().len();
                let mut selected = self.selected().into_iter().peekable();
                for i in 0..n {
                    if selected.peek() == Some(&i) {
                        selected.next();
                    } else {
                        send![&*idx,addIndex:i]
                    }
                }
                send![&*self.table,selectRowIndexes:&*idx,byExtendingSelection:false]
            }
            30 => {
                let _: bool = msg_send![&*self.window,makeFirstResponder:&*self.field];
                send![&*self.field,selectText:NIL]
            }
            31 => {
                let Some(v) = form(
                    tr!(Advanced),
                    tr!(AdvancedHint),
                    &[
                        (tr!(IncludeWords), ""),
                        (tr!(ExcludeWords), ""),
                        (tr!(Extension), ""),
                        (tr!(FolderPath), ""),
                        (tr!(Size), ""),
                        (tr!(Modified), ""),
                        (tr!(FileContent), ""),
                    ],
                    tr!(Search),
                ) else {
                    return Ok(());
                };
                let mut terms = vec![];
                for (s, prefix) in v.iter().zip(["", "!", "ext:", "in:", "size:", "dm:", "content:"]) {
                    if !s.trim().is_empty() {
                        terms.push(format!("{}\"{}\"", prefix, s.trim().replace('"', "\"\"")))
                    }
                }
                self.set_query(&terms.join(" "))
            }
            32 => {
                self.offline.replace(None);
                self.set_query("");
                return self.perform(30, d);
            }
            33 => {
                self.prefs.borrow_mut().options.within = None;
                self.controls();
                self.submit()
            }
            34 => {
                let q = value(&self.field);
                let Some(v) = form(tr!(SaveFilter), tr!(FilterHint), &[(tr!(Name), ""), (tr!(Query), &q)], tr!(Save))
                else {
                    return Ok(());
                };
                let name = v[0].trim();
                if name.is_empty()
                    || name.contains([' ', ':', '<', '>', '|', '!'])
                    || TYPES.iter().any(|x| x.0 == name)
                    || v[1].trim().is_empty()
                {
                    return Err(tr!(FilterInvalid).into());
                }
                self.prefs.borrow_mut().filters.insert(name.into(), v[1].clone());
                self.controls()
            }
            35 => {
                let name = self.prefs.borrow().options.filter.clone();
                if !self.prefs.borrow().filters.contains_key(&name) {
                    return Err(tr!(SelectCustom).into());
                }
                if alert(tr!(ConfirmDeleteFilter), &name, tr!(Delete)) {
                    let mut p = self.prefs.borrow_mut();
                    p.filters.remove(&name);
                    p.options.filter.clear();
                    drop(p);
                    self.controls();
                    self.submit()
                }
            }
            36 => {
                let Some(dir) = choose(true, false, tr!(LimitHint)).pop() else {
                    return Ok(());
                };
                if !config_path(&dir.to_string_lossy(), &self.prefs.borrow()) {
                    return Err(tr!(AddToIndex).into());
                }
                self.prefs.borrow_mut().options.within = Some(dir);
                self.controls();
                self.submit()
            }
            37 => self.submit(),
            38 => {
                self.limit.set((self.limit.get() * 4).min(1_000_000));
                self.submit()
            }
            40..=53 | 69 | 71..=77 => {
                let mut p = self.prefs.borrow_mut();
                let o = &mut p.options;
                match tag {
                    40 => o.mode = Mode::Exact,
                    41 => o.mode = Mode::Fuzzy,
                    42 => o.mode = Mode::Content,
                    43 => o.case = !o.case,
                    44 => o.word = !o.word,
                    45 => o.path = !o.path,
                    46 => o.accents = !o.accents,
                    47 => o.regex = !o.regex,
                    48 => o.no_space = !o.no_space,
                    49 => o.no_punct = !o.no_punct,
                    50 => o.hide_hidden = !o.hide_hidden,
                    51 => o.folders_first = !o.folders_first,
                    52 => p.dense = !p.dense,
                    53 => p.private = !p.private,
                    69 => o.reverse = !o.reverse,
                    71..=77 => {
                        let name = COLUMNS[(tag - 70) as usize].0.to_owned();
                        if let Some(i) = p.columns.iter().position(|c| c == &name) {
                            p.columns.remove(i);
                        } else {
                            p.columns.push(name)
                        }
                    }
                    _ => (),
                }
                drop(p);
                self.controls();
                self.submit()
            }
            54..=56 => {
                let mut p = self.prefs.borrow_mut();
                match tag {
                    54 => p.floating = !p.floating,
                    55 => p.menu_bar = !p.menu_bar,
                    _ => p.shortcut = !p.shortcut,
                }
                drop(p);
                self.apply_window_preferences(d)?;
                self.persist()
            }
            57 => self.raise_window(),
            58 | 59 | 78..=80 => {
                let mut p = self.prefs.borrow_mut();
                match tag {
                    58 => p.exact_bytes = !p.exact_bytes,
                    59 => p.reveal_path = !p.reveal_path,
                    78 => p.zoom = p.zoom.saturating_add(1).min(6),
                    79 => p.zoom = p.zoom.saturating_sub(1).max(-2),
                    _ => p.zoom = 0,
                }
                let width = (if p.exact_bytes { 166.0f64 } else { 94.0 }) + (p.zoom.max(0) as f64) * 9.0;
                drop(p);
                send![&*self.columns[2],setWidth:width];
                self.sync_checks();
                send![&*self.table, reloadData];
                self.persist()
            }
            60 => {
                let mut p = self.prefs.borrow_mut();
                p.options.sort = Sort::Rank;
                p.options.reverse = false;
                drop(p);
                self.sync_checks();
                self.submit()
            }
            61..=68 => self.sort(COLUMNS[(tag - 61) as usize].3),
            90 => {
                let mut b = self.now();
                let Some(v) = form(tr!(BookmarkTitle), tr!(BookmarkHint), &[(tr!(Name), &b.query)], tr!(Bookmarks))
                else {
                    return Ok(());
                };
                b.name = v[0].trim().to_string();
                if b.name.is_empty() {
                    return Err(tr!(BookmarkNameNeeded).into());
                }
                let mut p = self.prefs.borrow_mut();
                p.bookmarks.retain(|s| s.name != b.name);
                p.bookmarks.push(b);
                drop(p);
                self.rebuild_menus(d)
            }
            91 => {
                let names = self.prefs.borrow().bookmarks.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
                if names.is_empty() {
                    return Err(tr!(NoBookmarks).into());
                }
                let Some(v) =
                    form(tr!(RemoveBookmark), &names.join("\n"), &[(tr!(BookmarkName), &names[0])], tr!(Remove))
                else {
                    return Ok(());
                };
                self.prefs.borrow_mut().bookmarks.retain(|b| b.name != v[0]);
                self.rebuild_menus(d)
            }
            92 => {
                let b = self.now();
                self.prefs.borrow_mut().home = Some(b);
                set(&self.stat, tr!(HomeSaved))
            }
            93 => {
                let b = self.prefs.borrow().home.clone().unwrap_or_default();
                self.visit(b)
            }
            94 => {
                self.prefs.borrow_mut().home = None;
            }
            95 | 96 => {
                let (from, to) =
                    if tag == 95 { (&self.restore, &self.forward) } else { (&self.forward, &self.restore) };
                let b = from.borrow_mut().pop();
                if let Some(b) = b {
                    to.borrow_mut().push(self.now());
                    self.restore(b)
                } else if tag == 95 {
                    let b = self.prefs.borrow().history.iter().find(|b| b.query != value(&self.field)).cloned();
                    if let Some(b) = b {
                        to.borrow_mut().push(self.now());
                        self.restore(b)
                    }
                }
            }
            97 => {
                let mut b = Bookmark { query: "runcount:>0".into(), ..Default::default() };
                b.options.sort = Sort::LastRun;
                b.options.reverse = true;
                self.visit(b)
            }
            98 => {
                if alert(tr!(ClearHistoryConfirm), tr!(KeepBookmarks), tr!(Clear)) {
                    let mut p = self.prefs.borrow_mut();
                    p.runs.clear();
                    p.history.clear();
                    drop(p);
                    self.restore.borrow_mut().clear();
                    self.forward.borrow_mut().clear();
                    set(&self.field, "");
                    self.persist();
                    self.rebuild_menus(d);
                    self.submit();
                    self.cx.clear_opened()?
                }
            }
            100 => {
                alert(concat!("All  ", env!("CARGO_PKG_VERSION")), tr!(AboutDetails), tr!(Ok));
            }
            101..=106 | 108 | 115 => return self.index_config(tag),
            107 => {
                self.cx.engine.save();
                set(&self.stat, tr!(SaveRequested))
            }
            109 => self.set_query("file: dupe:"),
            110 => self.set_query("file: sizedupe:"),
            111 => {
                if alert(tr!(VerifyDuplicates), tr!(VerifyHint), tr!(Start)) {
                    let mut b = self.now();
                    b.query = format!("{} file: hashdupe:", b.query);
                    b.options.mode = Mode::Exact;
                    self.visit(b)
                }
            }
            112 => self.set_query("empty:"),
            116 => self.set_query("partial:"),
            113 => {
                alert(tr!(Syntax), tr!(Cheatsheet), tr!(Ok));
            }
            300..=309 => {
                self.change_language(LANGUAGES[(tag - LANGUAGE_TAG) as usize], d);
                return Ok(());
            }
            119 => {
                let page = obj![class!(NSURL),URLWithString:&*ns("https://github.com/AuroraMackenzie/All")];
                let _: bool = msg_send![&*obj![class!(NSWorkspace),sharedWorkspace],openURL:&*page];
            }
            114 | 118 => {
                let lang = self.prefs.borrow().language;
                let doc = if tag == 118 { "Notices.md".to_owned() } else { format!("{}.lproj/Guide.md", lang.code()) };
                let p = std::env::current_exe()
                    .ok()
                    .and_then(|x| x.parent()?.parent().map(|c| c.join("Resources").join(doc)))
                    .filter(|f| f.exists())
                    .unwrap_or_else(|| config::base().join(if tag == 118 { "docs/Notices.md" } else { "README.md" }));
                let _: bool =
                    msg_send![&*obj![class!(NSWorkspace),sharedWorkspace],openURL:&*url(&p.to_string_lossy())];
            }
            1000..=1999 => {
                let b = self.prefs.borrow().bookmarks.get((tag - 1000) as usize).cloned();
                if let Some(b) = b {
                    self.visit(b)
                }
            }
            2000.. => {
                let b = self.prefs.borrow().history.get((tag - 2000) as usize).cloned();
                if let Some(b) = b {
                    self.visit(b)
                }
            }
            _ => (),
        }
        if !matches!(tag, 30 | 37 | 38 | 107 | 113 | 114) {
            self.persist()
        }
        Ok(())
    }
}
