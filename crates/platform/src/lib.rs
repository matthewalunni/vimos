//! The interface each OS backend (macOS now; Hyprland and Windows later) implements.
//! The core never sees platform handles: elements and scroll areas carry opaque ids
//! that the backend resolves.
use vimos_core::{
    Action, Arrow, Edge, Element, Key, MouseStep, Prefer, Rect, ScrollArea, SearchItem,
    SelectModifier,
};

pub type Result<T> = std::result::Result<T, PlatformError>;

#[derive(Debug)]
pub enum PlatformError {
    /// The process lacks the OS permission to read other apps (Accessibility on macOS).
    NotTrusted,
    /// Reading the screen (visual mode) needs Screen Recording permission.
    NoScreenRecording,
    NoFocusedWindow,
    Timeout,
    Other(String),
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlatformError::NotTrusted => write!(f, "vimos doesn't have accessibility permission"),
            PlatformError::NoScreenRecording => {
                write!(
                    f,
                    "vimos needs Screen Recording permission (System Settings → Privacy & Security)"
                )
            }
            PlatformError::NoFocusedWindow => write!(f, "no focused window"),
            PlatformError::Timeout => write!(f, "the app didn't answer in time"),
            PlatformError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for PlatformError {}

#[derive(Clone, Debug)]
pub struct WindowInfo {
    /// Bundle id on macOS, app id on Linux. Keys per-app config.
    pub app_id: String,
    pub frame: Rect,
}

pub trait Overlay {
    /// Draws `labels` at their frames, highlighting the `typed` prefix. A label goes at
    /// its frame's top-left corner, except on a zero-size frame (a point), where it's
    /// centred.
    fn show_labels(&self, labels: &[(Rect, String)], typed: &str);
    fn show_outline(&self, frame: Rect);
    /// Search UI: a `prompt` line at the bottom of `area`, a thin outline on each match
    /// and a strong one on `current`.
    fn show_search(&self, area: Rect, prompt: &str, matches: &[Rect], current: Option<Rect>);
    /// Grid mode: each cell outlined with its letter.
    fn show_grid(&self, area: Rect, cells: &[(Rect, char)]);
    fn hide(&self);
}

/// What key capture reports while a mode is active.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptureEvent {
    Key(Key),
    /// The OS turned the key tap off (e.g. a callback timed out). Keys may now leak.
    TapDisabled,
    /// A mouse button went down anywhere.
    MouseDown,
    /// A different window or app took focus.
    FocusChanged,
}

impl CaptureEvent {
    /// True for events after which the active mode must exit and the overlay hide.
    pub fn ends_mode(&self) -> bool {
        !matches!(self, CaptureEvent::Key(_))
    }
}

pub trait KeyCapture {
    /// Swallows every key until `stop`, handing each to `on_event`, along with the
    /// interruptions that must end the mode. No key reaches the app below.
    fn start(&self, on_event: Box<dyn FnMut(CaptureEvent) + Send>) -> Result<()>;
    fn stop(&self);
}

pub trait Platform {
    fn focused_window(&self) -> Result<WindowInfo>;
    fn actionable_elements(&self, w: &WindowInfo) -> Result<Vec<Element>>;
    fn scroll_areas(&self, w: &WindowInfo) -> Result<Vec<ScrollArea>>;
    /// Frame of the focused element of the app whose window `focused_window` last
    /// returned. It may be in another window or a sheet.
    fn focused_frame(&self) -> Option<Rect>;
    /// `Activate` with `Prefer::Press` tries the accessibility press and falls back to a
    /// click; with `Prefer::Click` it always clicks the element's center.
    fn perform(&self, w: &WindowInfo, e: &Element, action: Action, prefer: Prefer) -> Result<()>;
    fn scroll(&self, area: &ScrollArea, dx: f64, dy: f64) -> Result<()>;
    fn scroll_to(&self, area: &ScrollArea, edge: Edge) -> Result<()>;
    /// Sends an arrow key to the frontmost app (moves a list selection one row).
    fn send_arrow(&self, arrow: Arrow) -> Result<()>;
    /// Gives `area` keyboard focus so arrow keys reach it.
    fn focus_area(&self, area: &ScrollArea) -> Result<()>;
    /// Everything searchable in view in `area`, in document order (visible table rows by
    /// name, bounded in time; see the spec's search ruling).
    fn search_items(&self, area: &ScrollArea) -> Result<Vec<SearchItem>>;
    /// Scrolls search item `id` into view and selects it; returns its new frame.
    fn reveal(&self, id: u64) -> Result<Option<Rect>>;
    /// Frame of the whole display holding the centre of `near`, or the one under the
    /// pointer when `near` is `None` (top-left origin, like every frame here).
    fn display_frame(&self, near: Option<Rect>) -> Result<Rect>;
    fn click_at(&self, x: f64, y: f64, right: bool) -> Result<()>;
    /// Moves the pointer to `(x, y)` without clicking.
    fn move_pointer(&self, x: f64, y: f64) -> Result<()>;
    /// Visual mode: posts these left-button steps, with `modifier` held on each one so
    /// the app selects text even when a program inside it has taken the mouse.
    fn mouse(&self, steps: &[MouseStep], modifier: SelectModifier) -> Result<()>;
    /// Presses Cmd-C and waits for the clipboard to change (`Timeout` after 500 ms).
    fn copy_selection(&self) -> Result<()>;
    fn overlay(&self) -> &dyn Overlay;
    fn key_capture(&self) -> &dyn KeyCapture;
}
