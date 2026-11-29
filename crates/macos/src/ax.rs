//! Thin wrappers over the macOS Accessibility C API (adapted from `spike/`).
use crate::roles::{needs_press_lookup, role_from_ax, walk_children};
use accessibility_sys::*;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::string::CFString;
use std::ffi::c_void;
use vimos_core::{Rect, Role};

pub const SCAN_TIMEOUT: f32 = 0.1;
pub const PRIME_TIMEOUT: f32 = 1.0;
const MAX_NODES: usize = 5_000;
const MAX_DEPTH: usize = 60;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_arrays_are_not_arrays() {
        assert!(as_array(&CFString::new("not an array").as_CFType()).is_none());
        let arr = CFArray::from_CFTypes(&[CFString::new("a").as_CFType()]);
        assert_eq!(as_array(&arr.as_CFType()).map(|a| a.len()), Some(1));
    }

    #[test]
    fn empty_visible_rows_fall_back_to_all_children() {
        assert_eq!(pick_children(Some(vec![]), Some(9), vec![1, 2]), vec![1, 2]);
        assert_eq!(pick_children(None, Some(9), vec![1, 2]), vec![1, 2]);
        assert_eq!(
            pick_children(Some(vec![5]), Some(9), vec![1, 2]),
            vec![5, 9]
        );
        assert_eq!(pick_children(Some(vec![5]), None, vec![1, 2]), vec![5]);
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Pt {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Sz {
    w: f64,
    h: f64,
}

/// Sets the default messaging timeout for every element this process talks to. A timeout
/// set on an app element only covers that object, not the windows and children reached
/// through it, so without this a stalled app can block a scan for ~6 s.
pub fn set_global_timeout(seconds: f32) {
    let system = unsafe { AXUIElementCreateSystemWide() };
    unsafe { AXUIElementSetMessagingTimeout(system, seconds) };
    drop(unsafe { CFType::wrap_under_create_rule(system as CFTypeRef) });
}

/// Shows macOS's "allow Accessibility" prompt for this app (once per launch at most).
pub fn prompt_for_trust() -> bool {
    use core_foundation::dictionary::CFDictionary;
    let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
    let options =
        CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) }
}

pub fn is_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn el(v: &CFType) -> AXUIElementRef {
    v.as_CFTypeRef() as AXUIElementRef
}

pub fn app_element(pid: i32, timeout: f32) -> CFType {
    let app = unsafe { AXUIElementCreateApplication(pid) };
    unsafe { AXUIElementSetMessagingTimeout(app, timeout) };
    unsafe { CFType::wrap_under_create_rule(app as CFTypeRef) }
}

pub fn attr(e: &CFType, name: &str) -> Option<CFType> {
    let mut v: CFTypeRef = std::ptr::null();
    let n = CFString::new(name);
    let err = unsafe { AXUIElementCopyAttributeValue(el(e), n.as_concrete_TypeRef(), &mut v) };
    (err == kAXErrorSuccess && !v.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(v) })
}

pub fn set_bool(e: &CFType, name: &str, value: bool) -> i32 {
    let n = CFString::new(name);
    let b = if value {
        CFBoolean::true_value()
    } else {
        CFBoolean::false_value()
    };
    unsafe { AXUIElementSetAttributeValue(el(e), n.as_concrete_TypeRef(), b.as_CFTypeRef()) }
}

pub fn perform(e: &CFType, action: &str) -> bool {
    let a = CFString::new(action);
    unsafe { AXUIElementPerformAction(el(e), a.as_concrete_TypeRef()) == kAXErrorSuccess }
}

fn attrs(e: &CFType, names: &CFArray<CFString>) -> Vec<Option<CFType>> {
    let mut out: CFArrayRef = std::ptr::null();
    let err = unsafe {
        AXUIElementCopyMultipleAttributeValues(el(e), names.as_concrete_TypeRef(), 0, &mut out)
    };
    if err != kAXErrorSuccess || out.is_null() {
        return vec![None; names.len() as usize];
    }
    let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
    arr.iter()
        .map(|v| {
            let is_err = unsafe {
                v.type_of() == AXValueGetTypeID()
                    && AXValueGetType(v.as_CFTypeRef() as AXValueRef) == kAXValueTypeAXError
            };
            (!is_err).then(|| v.clone())
        })
        .collect()
}

fn ax_value<T: Default>(v: &CFType, ty: u32) -> Option<T> {
    let mut out = T::default();
    let ok = unsafe {
        AXValueGetValue(
            v.as_CFTypeRef() as AXValueRef,
            ty,
            &mut out as *mut T as *mut c_void,
        )
    };
    ok.then_some(out)
}

fn rect_from(pos: Option<&CFType>, size: Option<&CFType>) -> Option<Rect> {
    let p = ax_value::<Pt>(pos?, kAXValueTypeCGPoint)?;
    let s = ax_value::<Sz>(size?, kAXValueTypeCGSize)?;
    Some(Rect {
        x: p.x,
        y: p.y,
        w: s.w,
        h: s.h,
    })
}

pub fn frame(e: &CFType) -> Option<Rect> {
    rect_from(attr(e, "AXPosition").as_ref(), attr(e, "AXSize").as_ref())
}

pub fn string(v: &CFType) -> Option<String> {
    v.downcast::<CFString>().map(|s| s.to_string())
}

/// `v` as an array, or `None` when an app hands back something else for an array attribute.
fn as_array(v: &CFType) -> Option<CFArray<CFType>> {
    (v.type_of() == CFArray::<CFType>::type_id())
        .then(|| unsafe { CFArray::wrap_under_get_rule(v.as_CFTypeRef() as CFArrayRef) })
}

fn items(v: &CFType) -> Vec<CFType> {
    as_array(v)
        .map(|a| a.iter().map(|x| x.clone()).collect())
        .unwrap_or_default()
}

/// A table's children: its visible rows plus header when it reports any, else everything.
fn pick_children<T>(visible: Option<Vec<T>>, header: Option<T>, all: Vec<T>) -> Vec<T> {
    match visible {
        Some(rows) if !rows.is_empty() => rows.into_iter().chain(header).collect(),
        _ => all,
    }
}

fn has_press(e: &CFType) -> bool {
    has_action(e, &["AXPress"])
}

/// True if `e` offers any of `actions`.
fn has_action(e: &CFType, actions: &[&str]) -> bool {
    let mut names: CFArrayRef = std::ptr::null();
    if unsafe { AXUIElementCopyActionNames(el(e), &mut names) } != kAXErrorSuccess
        || names.is_null()
    {
        return false;
    }
    let arr: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(names) };
    arr.iter()
        .any(|s| actions.contains(&s.to_string().as_str()))
}

/// Panes of apps that have no `AXScrollArea` but mark scrollable groups with page-scroll
/// actions (Catalyst apps such as Messages). A pane lists only the directions it can
/// still go (one at the bottom has just `AXScrollUpByPage`), and every descendant inherits
/// them, so the pane is the topmost group with either; the walk stops there. Frames are
/// clipped to the window.
pub fn page_scroll_groups(window: &CFType, window_frame: Rect) -> Vec<(CFType, Rect)> {
    const BUDGET: usize = 400;
    const LEAVES: [&str; 6] = [
        "AXStaticText",
        "AXImage",
        "AXButton",
        "AXTextArea",
        "AXTextField",
        "AXMenuButton",
    ];
    let names =
        CFArray::from_CFTypes(&["AXRole", "AXPosition", "AXSize", "AXChildren"].map(CFString::new));
    let mut out = Vec::new();
    let mut stack = vec![(window.clone(), 0usize)];
    let mut nodes = 0;
    while let Some((node, depth)) = stack.pop() {
        nodes += 1;
        if nodes > BUDGET || depth > MAX_DEPTH {
            break;
        }
        let v = attrs(&node, &names);
        let Some(role) = v[0].as_ref().and_then(string) else {
            continue;
        };
        if LEAVES.contains(&role.as_str()) {
            continue;
        }
        let visible =
            rect_from(v[1].as_ref(), v[2].as_ref()).and_then(|f| f.intersection(&window_frame));
        if depth > 0 && visible.is_none() {
            continue;
        }
        if role == "AXGroup" && has_action(&node, &["AXScrollDownByPage", "AXScrollUpByPage"]) {
            // Skip slivers (a one-line strip): nothing worth scrolling.
            if let Some(f) = visible.filter(|f| f.w >= 100.0 && f.h >= 100.0) {
                out.push((node, f));
            }
            continue;
        }
        let kids = v[3].as_ref().map(items).unwrap_or_default();
        stack.extend(kids.into_iter().rev().map(|k| (k, depth + 1)));
    }
    out
}

/// The app's focused window, else its main window, else its first window.
pub fn window_of(app: &CFType) -> Option<CFType> {
    attr(app, "AXFocusedWindow")
        .or_else(|| attr(app, "AXMainWindow"))
        .or_else(|| attr(app, "AXWindows").and_then(|w| items(&w).into_iter().next()))
}

pub struct Found {
    pub element: CFType,
    pub role: Role,
    pub frame: Rect,
    pub pressable: bool,
}

#[derive(Default)]
pub struct Scan {
    pub actionable: Vec<Found>,
    /// Debug counters: nodes visited and extra action-name lookups.
    pub nodes: usize,
    pub press_lookups: usize,
    pub roles: std::collections::BTreeMap<String, usize>,
    /// Scroll areas with their frames clipped to their visible part.
    pub scroll_areas: Vec<(CFType, Rect)>,
}

/// Walks the window's tree. Children of scroll areas are clipped to the scroll area,
/// so items scrolled out of view aren't hinted.
pub fn scan(window: &CFType, window_frame: Rect) -> Scan {
    let names = CFArray::from_CFTypes(
        &["AXRole", "AXPosition", "AXSize", "AXChildren", "AXEnabled"].map(CFString::new),
    );
    let mut out = Scan::default();
    let mut stack = vec![(window.clone(), 0usize, window_frame, false, false)];
    let mut nodes = 0;
    while let Some((node, depth, clip, in_row, in_web)) = stack.pop() {
        if nodes >= MAX_NODES || depth > MAX_DEPTH {
            continue;
        }
        nodes += 1;
        out.nodes = nodes;
        let v = attrs(&node, &names);
        let Some(role) = v[0].as_ref().and_then(string) else {
            continue;
        };
        *out.roles.entry(role.clone()).or_default() += 1;
        let frame = rect_from(v[1].as_ref(), v[2].as_ref());
        let enabled = v[4]
            .as_ref()
            .and_then(|b| b.downcast::<CFBoolean>())
            .is_none_or(bool::from);
        let mut child_clip = clip;
        if let Some(f) = frame {
            if depth > 0 && f.intersection(&clip).is_none() {
                continue;
            }
            if role == "AXScrollArea"
                && let Some(visible) = f.intersection(&clip)
            {
                out.scroll_areas.push((node.clone(), visible));
                child_clip = visible;
            }
            if enabled && depth > 0 {
                let known = role_from_ax(&role, false);
                let pressable = known.is_some()
                    || (needs_press_lookup(&role, in_row) && {
                        out.press_lookups += 1;
                        has_press(&node)
                    });
                if let Some(r) = known.or_else(|| role_from_ax(&role, pressable)) {
                    out.actionable.push(Found {
                        element: node.clone(),
                        role: r,
                        frame: f,
                        pressable,
                    });
                }
            }
        }
        if frame.is_none() && (role == "AXRow" || role == "AXCell") {
            // Off-screen table rows report no position; nothing under them is visible.
            continue;
        }
        if !walk_children(&role) {
            continue;
        }
        // Tables and outlines can hold thousands of rows; only the visible ones (and the
        // column header) can be targets, and asking each row for its frame is the slow part.
        let all = v[3].as_ref().map(items).unwrap_or_default();
        let children = if matches!(role.as_str(), "AXOutline" | "AXTable") {
            pick_children(
                attr(&node, "AXVisibleRows").map(|r| items(&r)),
                attr(&node, "AXHeader"),
                all,
            )
        } else {
            all
        };
        // The in-row shortcut is for native tables (Finder); web grids keep clickable
        // things inside rows, so it never applies under a web area.
        let child_in_web = in_web || role == "AXWebArea";
        let child_in_row = !child_in_web && (in_row || role == "AXRow");
        for k in children {
            stack.push((k, depth + 1, child_clip, child_in_row, child_in_web));
        }
    }
    out
}

/// Debug: every node under `window` (no pruning), one line each: depth, role, subrole,
/// frame and action names. For `vimos dump --tree`.
pub fn debug_tree(window: &CFType, max_nodes: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(window.clone(), 0usize)];
    while let Some((node, depth)) = stack.pop() {
        if out.len() >= max_nodes || depth > MAX_DEPTH {
            break;
        }
        let role = attr(&node, "AXRole")
            .and_then(|r| string(&r))
            .unwrap_or_default();
        let sub = attr(&node, "AXSubrole")
            .and_then(|r| string(&r))
            .unwrap_or_default();
        let f = frame(&node).map_or("-".into(), |r| {
            format!("({:.0},{:.0}) {:.0}x{:.0}", r.x, r.y, r.w, r.h)
        });
        let mut names: CFArrayRef = std::ptr::null();
        let actions = if unsafe { AXUIElementCopyActionNames(el(&node), &mut names) }
            == kAXErrorSuccess
            && !names.is_null()
        {
            let arr: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(names) };
            arr.iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(",")
        } else {
            String::new()
        };
        out.push(format!(
            "{}{role} {sub} {f} [{actions}]",
            "  ".repeat(depth)
        ));
        if let Some(kids) = attr(&node, "AXChildren") {
            let kids = items(&kids);
            for k in kids.into_iter().rev() {
                stack.push((k, depth + 1));
            }
        }
    }
    out
}

/// Text an element shows: its title, string value or description, whichever is set.
fn own_text(v: &[Option<CFType>]) -> Option<String> {
    v.iter()
        .flatten()
        .filter_map(string)
        .map(|t| t.trim().to_string())
        .find(|t| !t.is_empty())
}

/// A table row's name: the first text found under it (its first column), depth-first.
/// Reading every cell of every row is what made search slow.
fn row_text(node: &CFType, names: &CFArray<CFString>) -> String {
    let mut stack = vec![(node.clone(), 0usize)];
    let mut visited = 0;
    while let Some((n, depth)) = stack.pop() {
        visited += 1;
        if visited > 12 {
            break;
        }
        if depth > 4 {
            continue;
        }
        let v = attrs(&n, names);
        if depth > 0
            && let Some(t) = own_text(&v[1..4])
        {
            return t;
        }
        if let Some(kids) = &v[4] {
            stack.extend(items(kids).into_iter().rev().map(|k| (k, depth + 1)));
        }
    }
    String::new()
}

/// Search gives up after this long so the main thread (and key capture) never stalls.
const SEARCH_BUDGET: std::time::Duration = std::time::Duration::from_millis(400);

pub struct Searchable {
    pub element: CFType,
    pub text: String,
    pub frame: Option<Rect>,
}

/// Everything with text in view under `area`, in document order. A table row is one item
/// named by its first column; only a table's visible rows are read, and the whole walk is
/// capped at `SEARCH_BUDGET`.
pub fn search_items(area: &CFType) -> Vec<Searchable> {
    let started = std::time::Instant::now();
    let names = CFArray::from_CFTypes(
        &[
            "AXRole",
            "AXTitle",
            "AXValue",
            "AXDescription",
            "AXChildren",
            "AXPosition",
            "AXSize",
        ]
        .map(CFString::new),
    );
    let mut out = Vec::new();
    let mut stack = vec![(area.clone(), 0usize)];
    let mut nodes = 0;
    while let Some((node, depth)) = stack.pop() {
        if nodes >= MAX_NODES || started.elapsed() > SEARCH_BUDGET {
            break;
        }
        if depth > MAX_DEPTH {
            continue;
        }
        nodes += 1;
        let v = attrs(&node, &names);
        let role = v[0].as_ref().and_then(string).unwrap_or_default();
        let frame = rect_from(v[5].as_ref(), v[6].as_ref());
        if role == "AXRow" {
            let text = row_text(&node, &names);
            if !text.is_empty() {
                out.push(Searchable {
                    element: node,
                    text,
                    frame,
                });
            }
            continue;
        }
        // The pane and its list containers describe themselves ("list view"); they aren't
        // things to find.
        const CONTAINERS: [&str; 6] = [
            "AXScrollArea",
            "AXOutline",
            "AXTable",
            "AXList",
            "AXGroup",
            "AXSplitGroup",
        ];
        if depth > 0
            && !CONTAINERS.contains(&role.as_str())
            && let Some(text) = own_text(&v[1..4])
        {
            out.push(Searchable {
                element: node.clone(),
                text,
                frame,
            });
        }
        let all = v[4].as_ref().map(items).unwrap_or_default();
        let kids = if matches!(role.as_str(), "AXOutline" | "AXTable") {
            pick_children(attr(&node, "AXVisibleRows").map(|r| items(&r)), None, all)
        } else {
            all
        };
        // Reverse so popping visits children in document order.
        stack.extend(kids.into_iter().rev().map(|k| (k, depth + 1)));
    }
    out
}

/// Children of `e`, type-checked.
pub fn children(e: &CFType) -> Vec<CFType> {
    attr(e, "AXChildren").map(|k| items(&k)).unwrap_or_default()
}

/// The items of an array attribute (`AXRows`, `AXVisibleRows`), type-checked.
pub fn array(e: &CFType, name: &str) -> Vec<CFType> {
    attr(e, name).map(|k| items(&k)).unwrap_or_default()
}

/// How many values an array attribute holds, without copying them (a big folder can
/// have thousands of rows).
pub fn count(e: &CFType, name: &str) -> usize {
    let n = CFString::new(name);
    let mut c: core_foundation::base::CFIndex = 0;
    let err = unsafe { AXUIElementGetAttributeValueCount(el(e), n.as_concrete_TypeRef(), &mut c) };
    if err == kAXErrorSuccess {
        c.max(0) as usize
    } else {
        0
    }
}

/// The value at `index` of an array attribute, copying only that one.
pub fn nth(e: &CFType, name: &str, index: usize) -> Option<CFType> {
    let n = CFString::new(name);
    let mut out: CFArrayRef = std::ptr::null();
    let err = unsafe {
        AXUIElementCopyAttributeValues(el(e), n.as_concrete_TypeRef(), index as _, 1, &mut out)
    };
    if err != kAXErrorSuccess || out.is_null() {
        return None;
    }
    let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
    arr.get(0).map(|v| v.clone())
}

/// Sets an attribute to a list of elements, such as `AXSelectedRows`.
pub fn set_elements(e: &CFType, name: &str, values: &[CFType]) -> i32 {
    let n = CFString::new(name);
    let arr = CFArray::from_CFTypes(values);
    unsafe { AXUIElementSetAttributeValue(el(e), n.as_concrete_TypeRef(), arr.as_CFTypeRef()) }
}
