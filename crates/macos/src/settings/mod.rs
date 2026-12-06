//! The Settings window: a System Settings style sidebar (General, Hint, Scroll, Visual,
//! Grid) beside a scrolling page. It knows nothing about the daemon and reaches it only
//! through `SettingsHost`.
mod general;
mod pages;
mod recorder;

use block2::RcBlock;
use general::GeneralPage;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSControlTextEditingDelegate, NSEvent, NSFont, NSImage, NSImageView,
    NSLayoutConstraint, NSMenu, NSMenuItem, NSResponder, NSScrollView, NSSplitViewController,
    NSSplitViewItem, NSStackView, NSTableCellView, NSTableColumn, NSTableView,
    NSTableViewDataSource, NSTableViewDelegate, NSTableViewStyle, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSViewController, NSWindow,
    NSWindowDidResignKeyNotification, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_core_foundation::{CGFloat, CGSize};
use objc2_foundation::{
    NSEdgeInsets, NSIndexSet, NSInteger, NSNotification, NSNotificationCenter, NSObject,
    NSObjectProtocol, NSPoint, NSString, NSTimer,
};
use pages::ModePage;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use vimos_core::{Edit, PageId};

/// What the Settings window needs from the daemon.
pub trait SettingsHost {
    /// The current text of `config.toml` ("" when there is none), or why it can't be read.
    fn config_text(&self) -> Result<String, String>;
    /// Makes `edit` to `config.toml` as it is now, saves and applies it, or says why it
    /// didn't.
    fn apply(&self, edit: Edit) -> Result<(), String>;
    /// (Accessibility, Screen Recording) granted.
    fn permissions(&self) -> (bool, bool);
    fn suspend_hotkeys(&self);
    fn resume_hotkeys(&self) -> Vec<(u32, bool)>;
    /// Per hotkey id, whether the system accepted it.
    fn hotkey_status(&self) -> Vec<(u32, bool)>;
}

/// Space around a page's contents.
const INSET: CGFloat = 24.0;
/// How often the permission rows are refreshed while the window is open.
const REFRESH_SECS: f64 = 2.0;

struct Inner {
    window: Retained<NSWindow>,
    sidebar: Retained<NSTableView>,
    /// The scroll view on the right; its document view is the current page.
    page_scroll: Retained<NSScrollView>,
    general: GeneralPage,
    /// Hint, Scroll, Visual, Grid, in sidebar order.
    modes: Vec<ModePage>,
    page: Cell<PageId>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    // Table views hold their delegate and data source weakly: keep it alive here.
    _sidebar_target: Retained<SidebarTarget>,
    /// Cancels a recording when the window stops being key.
    _resign_observer: Retained<objc2::runtime::ProtocolObject<dyn NSObjectProtocol>>,
}

/// The Settings window. Create once and keep: closing only hides it.
pub struct SettingsWindow {
    inner: Rc<Inner>,
}

impl SettingsWindow {
    pub fn new(
        mtm: MainThreadMarker,
        host: Rc<dyn SettingsHost>,
        config_path: PathBuf,
    ) -> SettingsWindow {
        let inner = Rc::new_cyclic(|weak: &Weak<Inner>| {
            let target = SidebarTarget::new(mtm, weak.clone());
            let sidebar = sidebar_table(mtm, &target);
            let sidebar_scroll = NSScrollView::new(mtm);
            sidebar_scroll.setDocumentView(Some(&sidebar));
            sidebar_scroll.setHasVerticalScroller(true);
            sidebar_scroll.setDrawsBackground(false);

            let page_scroll = NSScrollView::new(mtm);
            page_scroll.setHasVerticalScroller(true);
            page_scroll.setDrawsBackground(false);
            // Flipped, so a short page sits at the top and a long one starts scrolled there.
            let page_host = FlippedView::new(mtm);
            page_host.setTranslatesAutoresizingMaskIntoConstraints(false);
            page_scroll.setDocumentView(Some(&page_host));
            let clip = page_scroll.contentView();
            activate(&[
                page_host
                    .topAnchor()
                    .constraintEqualToAnchor(&clip.topAnchor()),
                page_host
                    .leadingAnchor()
                    .constraintEqualToAnchor(&clip.leadingAnchor()),
                // As wide as the visible area, so long labels wrap.
                page_host
                    .widthAnchor()
                    .constraintEqualToAnchor(&clip.widthAnchor()),
            ]);

            let split = NSSplitViewController::new(mtm);
            let sidebar_item =
                NSSplitViewItem::sidebarWithViewController(&view_controller(mtm, &sidebar_scroll));
            sidebar_item.setMinimumThickness(170.0);
            sidebar_item.setMaximumThickness(260.0);
            sidebar_item.setCanCollapse(false);
            split.addSplitViewItem(&sidebar_item);
            split.addSplitViewItem(&NSSplitViewItem::splitViewItemWithViewController(
                &view_controller(mtm, &page_scroll),
            ));

            let window = NSWindow::windowWithContentViewController(&split);
            window.setTitle(&NSString::from_str("vimos Settings"));
            window.setStyleMask(
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable
                    | NSWindowStyleMask::FullSizeContentView,
            );
            // Like System Settings: the sidebar runs up behind the window buttons and each
            // page names itself.
            window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
            window.setTitlebarAppearsTransparent(true);
            window.setContentMinSize(CGSize::new(560.0, 420.0));
            window.setContentSize(CGSize::new(720.0, 500.0));
            // SAFETY: we keep the window in `Inner`; closing only hides it.
            unsafe { window.setReleasedWhenClosed(false) };
            window.center();

            let modes = PageId::ALL[1..]
                .iter()
                .map(|&p| ModePage::new(mtm, p, host.clone()))
                .collect();
            let block = RcBlock::new(|_: NonNull<NSNotification>| recorder::cancel_active());
            // SAFETY: the block only runs on the main thread: the window posts this
            // notification there, and a nil queue delivers it on the posting thread.
            let resign_observer = unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(NSWindowDidResignKeyNotification),
                    Some(&window),
                    None,
                    &block,
                )
            };
            install_main_menu(mtm);
            Inner {
                window,
                sidebar,
                page_scroll,
                general: GeneralPage::new(mtm, host, config_path),
                modes,
                page: Cell::new(PageId::General),
                timer: RefCell::new(None),
                _sidebar_target: target,
                _resign_observer: resign_observer,
            }
        });
        inner.show(PageId::General);
        SettingsWindow { inner }
    }

    /// Shows the window on `page`, in front and focused.
    pub fn open(&self, page: PageId) {
        let inner = &self.inner;
        inner.general.refresh();
        for mode in &inner.modes {
            mode.refresh();
        }
        inner.show(page);
        // Showing the page first: selecting the row calls back into `show`.
        let row = NSIndexSet::indexSetWithIndex(page.index());
        inner
            .sidebar
            .selectRowIndexes_byExtendingSelection(&row, false);
        // vimos is an accessory app run by launchd, so the cooperative `activate()` is
        // refused while another app is frontmost and the window opens behind it. The
        // forceful activation still works for this (Settings is always a direct user
        // request), and `orderFrontRegardless` puts the window in front even if not.
        let app = NSApplication::sharedApplication(MainThreadMarker::from(&*inner.window));
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        inner.window.makeKeyAndOrderFront(None);
        inner.window.orderFrontRegardless();
        start_refreshing(inner);
    }

    /// The page showing now, or last shown before the window was closed.
    pub fn page(&self) -> PageId {
        self.inner.page.get()
    }

    /// Whether the window is on screen (or minimized to the Dock).
    pub fn is_open(&self) -> bool {
        self.inner.is_open()
    }
}

impl Inner {
    fn is_open(&self) -> bool {
        self.window.isVisible() || self.window.isMiniaturized()
    }

    fn show(&self, page: PageId) {
        let view: &NSView = match page {
            PageId::General => self.general.view(),
            other => self.modes[other.index() - 1].view(),
        };
        if page != self.page.get() {
            recorder::cancel_active();
        }
        self.page.set(page);
        let host = self.page_host();
        if host.subviews().iter().any(|s| std::ptr::eq(&*s, view)) {
            return;
        }
        for old in host.subviews().iter() {
            old.removeFromSuperview();
        }
        view.setTranslatesAutoresizingMaskIntoConstraints(false);
        host.addSubview(view);
        activate(&[
            view.topAnchor().constraintEqualToAnchor(&host.topAnchor()),
            view.bottomAnchor()
                .constraintEqualToAnchor(&host.bottomAnchor()),
            view.leadingAnchor()
                .constraintEqualToAnchor(&host.leadingAnchor()),
            view.trailingAnchor()
                .constraintEqualToAnchor(&host.trailingAnchor()),
        ]);
        // To the top, which sits below the titlebar's inset: a page taller than the
        // window otherwise opens with its title under the titlebar.
        host.layoutSubtreeIfNeeded();
        let clip = self.page_scroll.contentView();
        clip.scrollToPoint(NSPoint::new(0.0, -clip.contentInsets().top));
        self.page_scroll.reflectScrolledClipView(&clip);
    }

    /// The scroll view's document view, which holds the current page.
    fn page_host(&self) -> Retained<NSView> {
        self.page_scroll
            .documentView()
            .expect("set in SettingsWindow::new")
    }
}

/// Refreshes the permission rows every `REFRESH_SECS` until the window is closed.
fn start_refreshing(inner: &Rc<Inner>) {
    if inner.timer.borrow().is_some() {
        return;
    }
    let weak = Rc::downgrade(inner);
    let block = RcBlock::new(move |timer: NonNull<NSTimer>| {
        let Some(inner) = weak.upgrade() else {
            // SAFETY: the timer passed to its own block is valid for the call.
            unsafe { timer.as_ref() }.invalidate();
            return;
        };
        if inner.is_open() {
            inner.general.refresh_permissions();
        } else {
            unsafe { timer.as_ref() }.invalidate();
            inner.timer.borrow_mut().take();
        }
    });
    // SAFETY: the block is 'static and only touches main-thread state from the main run
    // loop, where scheduled timers fire.
    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(REFRESH_SECS, true, &block)
    };
    *inner.timer.borrow_mut() = Some(timer);
}

fn view_controller(mtm: MainThreadMarker, view: &NSView) -> Retained<NSViewController> {
    let vc = NSViewController::new(mtm);
    vc.setView(view);
    vc
}

fn sidebar_table(mtm: MainThreadMarker, target: &SidebarTarget) -> Retained<NSTableView> {
    let table = NSTableView::new(mtm);
    table.setStyle(NSTableViewStyle::SourceList);
    table.setHeaderView(None);
    table.setAllowsEmptySelection(false);
    let column =
        NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &NSString::from_str("page"));
    table.addTableColumn(&column);
    // SAFETY: `target` implements both protocols and outlives the table (see `Inner`).
    unsafe {
        table.setDataSource(Some(ProtocolObject::from_ref(target)));
        table.setDelegate(Some(ProtocolObject::from_ref(target)));
    }
    table
}

/// SF Symbol for each page's sidebar row.
fn page_symbol(page: PageId) -> &'static str {
    match page {
        PageId::General => "gearshape",
        PageId::Hint => "cursorarrow.click",
        PageId::Scroll => "arrow.up.arrow.down",
        PageId::Visual => "text.cursor",
        PageId::Grid => "square.grid.3x3",
        PageId::Points => "circle.grid.3x3",
    }
}

fn sidebar_cell(mtm: MainThreadMarker, page: PageId) -> Retained<NSView> {
    let cell = NSTableCellView::new(mtm);
    let label = NSTextField::labelWithString(&NSString::from_str(page.title()), mtm);
    let row = NSStackView::new(mtm);
    row.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    row.setSpacing(6.0);
    if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(page_symbol(page)),
        None,
    ) {
        let icon = NSImageView::imageViewWithImage(&image, mtm);
        // Symbols differ in width: a fixed one lines the titles up.
        activate(&[icon.widthAnchor().constraintEqualToConstant(18.0)]);
        row.addArrangedSubview(&icon);
        // SAFETY: `icon` is a subview of `cell`, which keeps it alive.
        unsafe { cell.setImageView(Some(&icon)) };
    }
    row.addArrangedSubview(&label);
    // SAFETY: as above.
    unsafe { cell.setTextField(Some(&label)) };
    row.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(&row);
    activate(&[
        row.leadingAnchor()
            .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 4.0),
        row.centerYAnchor()
            .constraintEqualToAnchor(&cell.centerYAnchor()),
    ]);
    Retained::into_super(cell)
}

/// An empty page: a vertical stack, inset, starting with the page's title.
fn page_stack(mtm: MainThreadMarker, page: PageId) -> Retained<NSStackView> {
    let stack = NSStackView::new(mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    stack.setAlignment(objc2_app_kit::NSLayoutAttribute::Leading);
    stack.setSpacing(12.0);
    stack.setEdgeInsets(NSEdgeInsets {
        top: 16.0,
        left: INSET,
        bottom: INSET,
        right: INSET,
    });
    let title = NSTextField::labelWithString(&NSString::from_str(page.title()), mtm);
    title.setFont(Some(&NSFont::boldSystemFontOfSize(20.0)));
    stack.addArrangedSubview(&title);
    stack.setCustomSpacing_afterView(20.0, &title);
    stack
}

/// Makes `view`, already in `page`, as wide as the page's contents.
fn fill_width(page: &NSStackView, view: &NSView) {
    activate(&[view
        .widthAnchor()
        .constraintEqualToAnchor_constant(&page.widthAnchor(), -2.0 * INSET)]);
}

/// A main menu, so ⌘W and the editing shortcuts work in the window. vimos is an accessory
/// app, so the menu bar itself never shows. There's no Quit: that's in the menu bar icon.
fn install_main_menu(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    if app.mainMenu().is_some() {
        return;
    }
    let item = |title: &str, action, key: &str| {
        // SAFETY: a nil target sends `action` up the responder chain.
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        }
    };
    let submenu = |title: &str, items: &[Retained<NSMenuItem>]| {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for i in items {
            menu.addItem(i);
        }
        let top = NSMenuItem::new(mtm);
        top.setSubmenu(Some(&menu));
        top
    };
    let main = NSMenu::new(mtm);
    // The first menu is always the app menu.
    main.addItem(&submenu("vimos", &[]));
    main.addItem(&submenu(
        "Edit",
        &[
            item("Cut", objc2::sel!(cut:), "x"),
            item("Copy", objc2::sel!(copy:), "c"),
            item("Paste", objc2::sel!(paste:), "v"),
            item("Select All", objc2::sel!(selectAll:), "a"),
        ],
    ));
    main.addItem(&submenu(
        "Window",
        &[item("Close", objc2::sel!(performClose:), "w")],
    ));
    app.setMainMenu(Some(&main));
}

fn activate(constraints: &[Retained<NSLayoutConstraint>]) {
    for c in constraints {
        c.setActive(true);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `SidebarTarget` doesn't implement
    // Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosSettingsSidebar"]
    #[ivars = Weak<Inner>]
    struct SidebarTarget;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for SidebarTarget {}

    // SAFETY: no methods implemented.
    unsafe impl NSControlTextEditingDelegate for SidebarTarget {}

    // SAFETY: the signature matches the protocol.
    unsafe impl NSTableViewDataSource for SidebarTarget {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            PageId::ALL.len() as NSInteger
        }
    }

    // SAFETY: the signatures match the protocol.
    unsafe impl NSTableViewDelegate for SidebarTarget {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view_for_row(
            &self,
            _table: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            usize::try_from(row)
                .ok()
                .and_then(PageId::from_index)
                .map(|page| sidebar_cell(self.mtm(), page))
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            let Some(inner) = self.ivars().upgrade() else {
                return;
            };
            let row = inner.sidebar.selectedRow();
            if let Some(page) = usize::try_from(row).ok().and_then(PageId::from_index) {
                inner.show(page);
            }
        }
    }
);

define_class!(
    // SAFETY: NSView has no subclassing requirements; `FlippedView` doesn't implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosSettingsFlippedView"]
    struct FlippedView;

    impl FlippedView {
        // SAFETY: the signature matches `-[NSView isFlipped]`.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        // SAFETY: the signature matches `-[NSResponder mouseDown:]`.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            // A click on the page's background ends editing and recording, as in System
            // Settings.
            if let Some(window) = self.window() {
                window.makeFirstResponder(None);
            }
        }
    }
);

impl FlippedView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

impl SidebarTarget {
    fn new(mtm: MainThreadMarker, inner: Weak<Inner>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(inner);
        unsafe { msg_send![super(this), init] }
    }
}
