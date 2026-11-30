//! The menu bar icon: a template "V" with a menu of "Settings…" and "Quit vimos".
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBundleImageExtension, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSBundle, NSObject, NSObjectProtocol, NSString};

struct Callbacks {
    on_settings: Box<dyn Fn()>,
    on_quit: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `MenuTarget` doesn't implement Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosMenuTarget"]
    #[ivars = Callbacks]
    struct MenuTarget;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        // SAFETY: the signature matches a menu item action.
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_settings)();
        }

        // SAFETY: the signature matches a menu item action.
        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_quit)();
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker, callbacks: Callbacks) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(callbacks);
        unsafe { msg_send![super(this), init] }
    }
}

pub struct StatusItem {
    item: Retained<NSStatusItem>,
    // Menu items hold their target weakly: keep it alive here.
    _target: Retained<MenuTarget>,
}

impl StatusItem {
    pub fn new(
        mtm: MainThreadMarker,
        on_settings: Box<dyn Fn()>,
        on_quit: Box<dyn Fn()>,
    ) -> StatusItem {
        let target = MenuTarget::new(
            mtm,
            Callbacks {
                on_settings,
                on_quit,
            },
        );
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            // `menubar.png` / `menubar@2x.png` in the app bundle's Resources; running
            // outside the bundle there is no image, so show a plain "V".
            match NSBundle::mainBundle().imageForResource(&NSString::from_str("menubar")) {
                Some(image) => {
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                }
                None => button.setTitle(&NSString::from_str("V")),
            }
        }

        let menu = NSMenu::new(mtm);
        let add = |title: &str, action, key: &str| {
            let entry = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc(),
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(key),
                )
            };
            unsafe { entry.setTarget(Some(&target)) };
            menu.addItem(&entry);
        };
        add("Settings…", sel!(openSettings:), ",");
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Quit vimos", sel!(quit:), "");
        item.setMenu(Some(&menu));

        StatusItem {
            item,
            _target: target,
        }
    }

    pub fn set_visible(&self, visible: bool) {
        self.item.setVisible(visible);
    }
}
