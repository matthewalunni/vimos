//! `Platform` for macOS: Accessibility for elements and actions, synthesized input,
//! an overlay panel and an event tap. Everything here runs on the main thread.
use crate::ax::{self, PRIME_TIMEOUT, SCAN_TIMEOUT};
use crate::capture::Capture;
use crate::input;
use crate::overlay::MacOverlay;
use crate::roles::press_first;
use crate::rows;
use core_foundation::base::CFType;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    NSWorkspace,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;
use vimos_core::{
    Action, Arrow, Edge, Element, ElementId, MouseStep, Prefer, Rect, ScrollArea, ScrollAreaId,
    SearchItem, SelectModifier, uncover_sidebars,
};
use vimos_platform::{KeyCapture, Overlay, Platform, PlatformError, Result, WindowInfo};

/// A scan finding fewer than this in a just-primed Electron app triggers one retry.
const RETRY_BELOW: usize = 5;
const RETRY_WAIT: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Last {
    pid: i32,
    app: Option<CFType>,
    window: Option<CFType>,
    elements: Vec<CFType>,
    areas: Vec<CFType>,
    search: Vec<CFType>,
}

pub struct MacPlatform {
    overlay: MacOverlay,
    capture: Capture,
    last: RefCell<Last>,
    electron: RefCell<HashMap<i32, bool>>,
    primed: RefCell<HashSet<i32>>,
    retried: RefCell<HashSet<i32>>,
}

impl MacPlatform {
    /// The pane's row list (an outline or table, such as Finder's file list), if it is one
    /// or holds one directly.
    fn row_container(&self, area: &ScrollArea) -> Option<CFType> {
        let el = self.last.borrow().areas.get(area.id.0 as usize).cloned()?;
        let role = |e: &CFType| {
            ax::attr(e, "AXRole")
                .and_then(|r| ax::string(&r))
                .unwrap_or_default()
        };
        if rows::is_row_container(&role(&el)) {
            return Some(el);
        }
        ax::children(&el)
            .into_iter()
            .find(|c| rows::is_row_container(&role(c)))
    }

    pub fn new(mtm: MainThreadMarker, font_size: f64) -> Result<MacPlatform> {
        if !ax::is_trusted() {
            return Err(PlatformError::NotTrusted);
        }
        ax::set_global_timeout(SCAN_TIMEOUT);
        Ok(MacPlatform {
            overlay: MacOverlay::new(mtm, font_size),
            capture: Capture::new()?,
            last: RefCell::default(),
            electron: RefCell::default(),
            primed: RefCell::default(),
            retried: RefCell::default(),
        })
    }

    pub fn set_font_size(&mut self, size: f64) {
        self.overlay.set_font_size(size);
    }

    /// The app the last scan looked at.
    pub fn current_pid(&self) -> i32 {
        self.last.borrow().pid
    }

    fn is_electron(&self, pid: i32) -> bool {
        *self.electron.borrow_mut().entry(pid).or_insert_with(|| {
            NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                .and_then(|app| app.bundleURL())
                .and_then(|url| url.path())
                .is_some_and(|p| {
                    Path::new(&p.to_string())
                        .join("Contents/Frameworks/Electron Framework.framework")
                        .exists()
                })
        })
    }

    /// Asks an Electron app to expose its accessibility tree. It takes effect the next
    /// time the app is activated (see the spec's spike findings).
    pub fn prime(&self, pid: i32) {
        if !self.is_electron(pid) || self.primed.borrow().contains(&pid) {
            return;
        }
        let app = ax::app_element(pid, PRIME_TIMEOUT);
        if ax::set_bool(&app, "AXManualAccessibility", true) == 0 {
            self.primed.borrow_mut().insert(pid);
        }
    }

    /// Primes every running regular app that is built on Electron.
    pub fn prime_running(&self) {
        for app in NSWorkspace::sharedWorkspace().runningApplications().iter() {
            if app.activationPolicy() == NSApplicationActivationPolicy::Regular {
                self.prime(app.processIdentifier());
            }
        }
    }

    fn element(&self, id: ElementId) -> Option<CFType> {
        self.last.borrow().elements.get(id.0 as usize).cloned()
    }

    /// Targets `pid`'s focused window (what `focused_window` does for the frontmost app).
    /// Also used by `vimos dump <pid>` to inspect an app without switching to it.
    pub fn window_of_pid(&self, pid: i32) -> Result<WindowInfo> {
        self.prime(pid);
        let app = ax::app_element(pid, SCAN_TIMEOUT);
        // Slow apps (Messages) can miss the short timeout on the first call; give the
        // window lookup one longer try before giving up.
        let window = ax::window_of(&app)
            .or_else(|| ax::window_of(&ax::app_element(pid, PRIME_TIMEOUT)))
            .ok_or(PlatformError::NoFocusedWindow)?;
        let frame = ax::frame(&window).ok_or(PlatformError::NoFocusedWindow)?;
        let app_id = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|a| a.bundleIdentifier())
            .map(|s| s.to_string())
            .unwrap_or_default();
        *self.last.borrow_mut() = Last {
            pid,
            app: Some(app),
            window: Some(window),
            ..Last::default()
        };
        Ok(WindowInfo { app_id, frame })
    }

    /// Debug: the unpruned tree of the last window.
    pub fn tree(&self, max_nodes: usize) -> Vec<String> {
        self.last
            .borrow()
            .window
            .as_ref()
            .map(|w| ax::debug_tree(w, max_nodes))
            .unwrap_or_default()
    }

    /// Debug: one timed scan of the last window with its counters.
    pub fn profile(&self) -> String {
        let t = std::time::Instant::now();
        match self.scan_last() {
            Ok(s) => format!(
                "{} ms, {} nodes, {} press lookups, {} actionable\n{:?}",
                t.elapsed().as_millis(),
                s.nodes,
                s.press_lookups,
                s.actionable.len(),
                s.roles
            ),
            Err(e) => e.to_string(),
        }
    }

    fn scan_last(&self) -> Result<ax::Scan> {
        let last = self.last.borrow();
        let window = last.window.as_ref().ok_or(PlatformError::NoFocusedWindow)?;
        let frame = ax::frame(window).ok_or(PlatformError::NoFocusedWindow)?;
        Ok(ax::scan(window, frame))
    }
}

impl Platform for MacPlatform {
    fn focused_window(&self) -> Result<WindowInfo> {
        let front = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .ok_or(PlatformError::NoFocusedWindow)?;
        self.window_of_pid(front.processIdentifier())
    }

    fn actionable_elements(&self, _w: &WindowInfo) -> Result<Vec<Element>> {
        let mut scan = self.scan_last()?;
        let pid = self.last.borrow().pid;
        if scan.actionable.len() < RETRY_BELOW
            && self.is_electron(pid)
            && self.retried.borrow_mut().insert(pid)
        {
            // Only nudge an app that is already frontmost, so focus can't move.
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                .filter(|a| a.isActive())
            {
                app.activateWithOptions(NSApplicationActivationOptions::empty());
                std::thread::sleep(RETRY_WAIT);
                let window = self.last.borrow().app.as_ref().and_then(ax::window_of);
                if let Some(window) = window {
                    self.last.borrow_mut().window = Some(window);
                }
                scan = self.scan_last()?;
            }
        }
        let mut last = self.last.borrow_mut();
        last.elements.clear();
        let mut out = Vec::with_capacity(scan.actionable.len());
        for (i, f) in scan.actionable.into_iter().enumerate() {
            last.elements.push(f.element);
            out.push(Element {
                id: ElementId(i as u64),
                role: f.role,
                frame: f.frame,
                pressable: f.pressable,
            });
        }
        Ok(out)
    }

    fn scroll_areas(&self, _w: &WindowInfo) -> Result<Vec<ScrollArea>> {
        let scan = self.scan_last()?;
        // No scroll areas: look for Catalyst panes, which only the wheel can move.
        let (found, wheel_only) = if scan.scroll_areas.is_empty() {
            let last = self.last.borrow();
            let window = last.window.as_ref().ok_or(PlatformError::NoFocusedWindow)?;
            let frame = ax::frame(window).ok_or(PlatformError::NoFocusedWindow)?;
            let groups = ax::page_scroll_groups(window, frame);
            let frames = uncover_sidebars(&groups.iter().map(|(_, f)| *f).collect::<Vec<_>>());
            (
                groups
                    .into_iter()
                    .zip(frames)
                    .map(|((el, _), f)| (el, f))
                    .collect(),
                true,
            )
        } else {
            (scan.scroll_areas, false)
        };
        let mut last = self.last.borrow_mut();
        last.areas.clear();
        let mut out = Vec::new();
        for (i, (el, frame)) in found.into_iter().enumerate() {
            last.areas.push(el);
            out.push(ScrollArea {
                id: ScrollAreaId(i as u64),
                frame,
                wheel_only,
            });
        }
        Ok(out)
    }

    fn focused_frame(&self) -> Option<Rect> {
        let focused = self
            .last
            .borrow()
            .app
            .as_ref()
            .and_then(|a| ax::attr(a, "AXFocusedUIElement"))?;
        ax::frame(&focused)
    }

    fn perform(&self, _w: &WindowInfo, e: &Element, action: Action, prefer: Prefer) -> Result<()> {
        let at = input::center(e.frame);
        let el = self.element(e.id);
        match action {
            Action::RightClick => input::click(at, true),
            Action::Focus => {
                if el
                    .as_ref()
                    .is_none_or(|el| ax::set_bool(el, "AXFocused", true) != 0)
                {
                    input::click(at, false);
                }
            }
            Action::Activate => {
                let pressed = prefer == Prefer::Press
                    && press_first(e.role)
                    && el.as_ref().is_some_and(|el| ax::perform(el, "AXPress"));
                if !pressed {
                    input::click(at, false);
                }
            }
        }
        Ok(())
    }

    fn scroll(&self, area: &ScrollArea, dx: f64, dy: f64) -> Result<()> {
        // In a row list, move the selection like j/k do, so a later j/k carries on from
        // here instead of jumping back to wherever the selection was left.
        if dx == 0.0
            && dy != 0.0
            && let Some(list) = self.row_container(area)
        {
            let rows = rows::half_page_rows(ax::array(&list, "AXVisibleRows").len());
            let arrow = if dy > 0.0 { Arrow::Down } else { Arrow::Up };
            for _ in 0..rows {
                input::send_arrow(arrow);
            }
            return Ok(());
        }
        input::scroll_at(input::center(area.frame), dx, dy);
        Ok(())
    }

    fn scroll_to(&self, area: &ScrollArea, edge: Edge) -> Result<()> {
        if let Some(list) = self.row_container(area) {
            let count = ax::count(&list, "AXRows");
            for i in rows::edge_candidates(count, edge, 4) {
                let Some(row) = ax::nth(&list, "AXRows", i) else {
                    continue;
                };
                // Replace the selection; if the app refuses, select the row itself.
                if ax::set_elements(&list, "AXSelectedRows", std::slice::from_ref(&row)) != 0 {
                    ax::set_bool(&row, "AXSelected", true);
                }
                if ax::array(&list, "AXSelectedRows").is_empty() {
                    continue; // not a selectable row (Finder's list starts with one)
                }
                ax::perform(&row, "AXScrollToVisible");
                // Finder ignores AXScrollToVisible on its rows, and an arrow pressed at the
                // edge doesn't scroll either. One step away and one back leaves the same
                // row selected, and the app scrolls it into view.
                let (away, back) = if edge == Edge::Top {
                    (Arrow::Down, Arrow::Up)
                } else {
                    (Arrow::Up, Arrow::Down)
                };
                input::send_arrow(away);
                input::send_arrow(back);
                return Ok(());
            }
        }
        input::scroll_to(input::center(area.frame), edge);
        Ok(())
    }

    fn send_arrow(&self, arrow: Arrow) -> Result<()> {
        input::send_arrow(arrow);
        Ok(())
    }

    fn focus_area(&self, area: &ScrollArea) -> Result<()> {
        let Some(el) = self.last.borrow().areas.get(area.id.0 as usize).cloned() else {
            return Ok(());
        };
        const FOCUSABLE: [&str; 5] = ["AXOutline", "AXTable", "AXList", "AXTextArea", "AXWebArea"];
        let target = ax::children(&el)
            .into_iter()
            .find(|c| {
                ax::attr(c, "AXRole")
                    .and_then(|r| ax::string(&r))
                    .is_some_and(|r| FOCUSABLE.contains(&r.as_str()))
            })
            .unwrap_or(el);
        ax::set_bool(&target, "AXFocused", true);
        Ok(())
    }

    fn search_items(&self, area: &ScrollArea) -> Result<Vec<SearchItem>> {
        let Some(el) = self.last.borrow().areas.get(area.id.0 as usize).cloned() else {
            return Ok(vec![]);
        };
        let found = ax::search_items(&el);
        let mut last = self.last.borrow_mut();
        last.search.clear();
        let mut out = Vec::with_capacity(found.len());
        for (i, f) in found.into_iter().enumerate() {
            last.search.push(f.element);
            out.push(SearchItem {
                id: i as u64,
                text: f.text,
                frame: f.frame.unwrap_or(Rect {
                    x: 0.,
                    y: 0.,
                    w: 0.,
                    h: 0.,
                }),
            });
        }
        Ok(out)
    }

    fn reveal(&self, id: u64) -> Result<Option<Rect>> {
        let Some(el) = self.last.borrow().search.get(id as usize).cloned() else {
            return Ok(None);
        };
        ax::perform(&el, "AXScrollToVisible");
        // Give the app a moment to move the item before reading its new frame.
        std::thread::sleep(Duration::from_millis(40));
        let frame = ax::frame(&el);
        if ax::set_bool(&el, "AXSelected", true) != 0
            && let Some(f) = frame
        {
            input::click(input::center(f), false);
        }
        Ok(frame)
    }

    fn display_frame(&self, near: Option<Rect>) -> Result<Rect> {
        use core_graphics::display::CGDisplay;
        use core_graphics::event::CGEvent;
        use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
        let to_rect = |d: CGDisplay| {
            let b = d.bounds();
            Rect {
                x: b.origin.x,
                y: b.origin.y,
                w: b.size.width,
                h: b.size.height,
            }
        };
        let displays: Vec<Rect> = CGDisplay::active_displays()
            .map_err(|e| PlatformError::Other(format!("can't list displays ({e})")))?
            .into_iter()
            .map(|id| to_rect(CGDisplay::new(id)))
            .collect();
        // Without a window: a zero-size frame at the pointer.
        let pointer = || {
            CGEventSource::new(CGEventSourceStateID::HIDSystemState)
                .ok()
                .and_then(|s| CGEvent::new(s).ok())
                .map(|e| {
                    let p = e.location();
                    Rect {
                        x: p.x,
                        y: p.y,
                        w: 0.0,
                        h: 0.0,
                    }
                })
        };
        let Some(target) = near.or_else(pointer) else {
            return Ok(to_rect(CGDisplay::main()));
        };
        // The display holding the target's centre, else the one it overlaps most.
        let (cx, cy) = (target.x + target.w / 2.0, target.y + target.h / 2.0);
        let overlap = |d: &Rect| d.intersection(&target).map_or(0.0, |r| r.area());
        Ok(displays
            .iter()
            .find(|d| cx >= d.x && cx < d.x + d.w && cy >= d.y && cy < d.y + d.h)
            .or_else(|| {
                displays
                    .iter()
                    .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
            })
            .copied()
            .unwrap_or_else(|| to_rect(CGDisplay::main())))
    }

    fn click_at(&self, x: f64, y: f64, right: bool) -> Result<()> {
        input::click(core_graphics::geometry::CGPoint::new(x, y), right);
        Ok(())
    }

    fn move_pointer(&self, x: f64, y: f64) -> Result<()> {
        input::move_to(core_graphics::geometry::CGPoint::new(x, y));
        Ok(())
    }

    fn mouse(&self, steps: &[MouseStep], modifier: SelectModifier) -> Result<()> {
        input::mouse(steps, modifier);
        Ok(())
    }

    fn copy_selection(&self) -> Result<()> {
        if input::copy() {
            Ok(())
        } else {
            Err(PlatformError::Timeout)
        }
    }

    fn overlay(&self) -> &dyn Overlay {
        &self.overlay
    }

    fn key_capture(&self) -> &dyn KeyCapture {
        &self.capture
    }
}

/// One line per element for `vimos dump`.
pub fn describe(e: &Element) -> String {
    let Rect { x, y, w, h } = e.frame;
    format!(
        "{:?} at ({x:.0},{y:.0}) {w:.0}x{h:.0}{}",
        e.role,
        if e.pressable { " press" } else { "" }
    )
}
