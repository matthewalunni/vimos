//! Throwaway spike: can we read Slack's accessibility tree from Rust, and how fast?
//! Usage: cargo run --release -- <pid>
use accessibility_sys::*;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::string::CFString;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Pt { x: f64, y: f64 }
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Sz { w: f64, h: f64 }

const ACTIONABLE_ROLES: &[&str] = &[
    "AXButton", "AXLink", "AXCheckBox", "AXRadioButton", "AXTab", "AXMenuItem",
    "AXRow", "AXCell", "AXTextField", "AXTextArea",
];

fn attr(el: AXUIElementRef, name: &str) -> Option<CFType> {
    let mut v: CFTypeRef = std::ptr::null();
    let n = CFString::new(name);
    let e = unsafe { AXUIElementCopyAttributeValue(el, n.as_concrete_TypeRef(), &mut v) };
    if e != kAXErrorSuccess || v.is_null() { None } else { Some(unsafe { CFType::wrap_under_create_rule(v) }) }
}

/// One IPC round trip for several attributes. Missing ones come back as AXValue errors → None.
fn attrs(el: AXUIElementRef, names: &CFArray<CFString>) -> Vec<Option<CFType>> {
    let mut out: CFArrayRef = std::ptr::null();
    let e = unsafe { AXUIElementCopyMultipleAttributeValues(el, names.as_concrete_TypeRef(), 0, &mut out) };
    if e != kAXErrorSuccess || out.is_null() { return vec![None; names.len() as usize]; }
    let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
    arr.iter().map(|v| {
        let r = v.as_CFTypeRef();
        unsafe {
            if v.type_of() == AXValueGetTypeID() && AXValueGetType(r as AXValueRef) == kAXValueTypeAXError { None } else { Some(v.clone()) }
        }
    }).collect()
}

fn ax_value<T: Default>(v: &CFType, ty: u32) -> Option<T> {
    let mut out = T::default();
    let ok = unsafe { AXValueGetValue(v.as_CFTypeRef() as AXValueRef, ty, &mut out as *mut T as *mut c_void) };
    ok.then_some(out)
}

fn has_press(el: AXUIElementRef) -> bool {
    let mut names: CFArrayRef = std::ptr::null();
    if unsafe { AXUIElementCopyActionNames(el, &mut names) } != kAXErrorSuccess || names.is_null() { return false; }
    let arr: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(names) };
    arr.iter().any(|s| s.to_string() == "AXPress")
}

#[derive(Default)]
struct Stats { nodes: usize, actionable: usize, sized: usize, by_role: BTreeMap<String, usize>, errors: usize }

fn walk(window: &CFType) -> (Stats, Duration) {
    let names = CFArray::from_CFTypes(&["AXRole", "AXPosition", "AXSize", "AXChildren"].map(CFString::new));
    let start = Instant::now();
    let mut st = Stats::default();
    let mut stack = vec![(window.clone(), 0usize)];
    while let Some((node, depth)) = stack.pop() {
        if st.nodes >= 20_000 || depth > 80 { continue; }
        st.nodes += 1;
        let el = node.as_CFTypeRef() as AXUIElementRef;
        let v = attrs(el, &names);
        let role = v[0].as_ref().and_then(|r| r.downcast::<CFString>()).map(|s| s.to_string());
        let Some(role) = role else { st.errors += 1; continue };
        let pos = v[1].as_ref().and_then(|p| ax_value::<Pt>(p, kAXValueTypeCGPoint));
        let size = v[2].as_ref().and_then(|s| ax_value::<Sz>(s, kAXValueTypeCGSize));
        let sized = matches!((pos, size), (Some(_), Some(s)) if s.w > 0.0 && s.h > 0.0);
        if ACTIONABLE_ROLES.contains(&role.as_str()) || has_press(el) {
            st.actionable += 1;
            if sized { st.sized += 1; }
            *st.by_role.entry(role.clone()).or_default() += 1;
        }
        if let Some(kids) = &v[3] {
            let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(kids.as_CFTypeRef() as CFArrayRef) };
            for k in arr.iter() { stack.push((k.clone(), depth + 1)); }
        }
    }
    (st, start.elapsed())
}

fn report(label: &str, (st, t): (Stats, Duration)) {
    println!("== {label}: {} ms, {} nodes, {} actionable ({} with a frame), {} unreadable",
        t.as_millis(), st.nodes, st.actionable, st.sized, st.errors);
    for (r, n) in &st.by_role { println!("   {r:<16} {n}"); }
}

fn main() {
    let pid: i32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).expect("usage: vimos-spike <pid>");
    if !unsafe { AXIsProcessTrusted() } {
        eprintln!("grant Accessibility to your terminal in System Settings → Privacy & Security → Accessibility");
        std::process::exit(1);
    }
    let app = unsafe { AXUIElementCreateApplication(pid) };
    let app_cf = unsafe { CFType::wrap_under_create_rule(app as CFTypeRef) };
    unsafe { AXUIElementSetMessagingTimeout(app, std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(0.1)) };
    let flag = CFString::new("AXManualAccessibility");
    let err = unsafe { AXUIElementSetAttributeValue(app, flag.as_concrete_TypeRef(), CFBoolean::true_value().as_CFTypeRef()) };
    println!("AXManualAccessibility set → AXError {err}");

    let window = || attr(app, "AXFocusedWindow").or_else(|| attr(app, "AXMainWindow"))
        .or_else(|| attr(app, "AXWindows").and_then(|w| {
            let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(w.as_CFTypeRef() as CFArrayRef) };
            arr.iter().next().map(|x| x.clone())
        }));
    let Some(w) = window() else { eprintln!("no window found for pid {pid}"); std::process::exit(2) };
    report("walk 1 (right after priming)", walk(&w));
    std::thread::sleep(Duration::from_millis(100));
    let w = window().unwrap_or(w);
    report("walk 2 (after 100 ms)", walk(&w));
    report("walk 3 (warm)", walk(&w));
    drop(app_cf);
}
