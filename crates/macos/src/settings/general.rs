//! The General page: permission status, the menu bar icon switch and the config file.
use super::{SettingsHost, fill_width, page_stack};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBox, NSBoxType, NSButton, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont,
    NSImage, NSImageView, NSLayoutAttribute, NSLineBreakMode, NSStackView, NSStackViewGravity,
    NSTextField, NSUserInterfaceLayoutOrientation, NSView, NSWorkspace,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use vimos_core::{Config, ConfigDoc, Edit, PageId};

const ACCESSIBILITY_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
const SCREEN_RECORDING_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

/// What the page can show about `config.toml`.
#[derive(Debug, PartialEq, Eq)]
enum ConfigState {
    Valid {
        menu_bar_icon: bool,
    },
    /// Doesn't parse: show why, and save nothing (we never overwrite a broken file).
    Broken(String),
}

/// `text` is `config.toml` as read, or why it couldn't be.
fn config_state(text: Result<String, String>) -> ConfigState {
    let text = match text {
        Ok(text) => text,
        Err(e) => return ConfigState::Broken(e),
    };
    match ConfigDoc::parse(&text) {
        Ok(_) => ConfigState::Valid {
            menu_bar_icon: Config::parse(&text).0.general.menu_bar_icon,
        },
        Err(e) => ConfigState::Broken(format!("config.toml has an error: {e}")),
    }
}

/// The edit the "Show menu bar icon" switch makes.
fn menu_bar_icon_edit(on: bool) -> Edit {
    Edit::set_bool(&["general"], "menu_bar_icon", on)
}

/// `path` with the home directory written as `~`.
fn display_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// What "Reveal in Finder" selects: the file, or the nearest folder above it that exists.
fn reveal_target(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.exists())
}

/// One permission: a check mark when granted, else what's missing and a way to fix it.
struct PermissionRow {
    granted: Retained<NSView>,
    missing: Retained<NSStackView>,
}

impl PermissionRow {
    fn set(&self, granted: bool) {
        self.granted.setHidden(!granted);
        self.missing.setHidden(granted);
    }
}

struct State {
    host: Rc<dyn SettingsHost>,
    config_path: PathBuf,
    accessibility: PermissionRow,
    screen_recording: PermissionRow,
    menu_bar_icon: Retained<NSButton>,
    /// The red line at the bottom: a broken config or a failed save.
    error: Retained<NSTextField>,
    // Controls hold their target weakly: keep it alive here.
    _target: Retained<GeneralTarget>,
}

pub(super) struct GeneralPage {
    view: Retained<NSStackView>,
    state: Rc<State>,
}

impl GeneralPage {
    pub(super) fn new(
        mtm: MainThreadMarker,
        host: Rc<dyn SettingsHost>,
        config_path: PathBuf,
    ) -> GeneralPage {
        let page = page_stack(mtm, PageId::General);
        let state = Rc::new_cyclic(|weak: &Weak<State>| {
            let target = GeneralTarget::new(mtm, weak.clone());
            let accessibility = permission_row(
                mtm,
                &page,
                &target,
                "Accessibility",
                None,
                "vimos needs Accessibility",
                sel!(openAccessibility:),
            );
            let screen_recording = permission_row(
                mtm,
                &page,
                &target,
                "Screen Recording",
                Some("Needed for visual mode"),
                "vimos needs Screen Recording",
                sel!(openScreenRecording:),
            );
            separator(mtm, &page);

            // SAFETY: `target` outlives the button (see `GeneralPage`).
            let menu_bar_icon = unsafe {
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str("Show menu bar icon"),
                    Some(&target),
                    Some(sel!(toggleMenuBarIcon:)),
                    mtm,
                )
            };
            page.addArrangedSubview(&menu_bar_icon);
            separator(mtm, &page);

            let home = std::env::var_os("HOME").map(PathBuf::from);
            let path_label = secondary_label(mtm, &display_path(&config_path, home.as_deref()));
            path_label.setSelectable(true);
            path_label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
            // SAFETY: as above.
            let reveal = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Reveal in Finder"),
                    Some(&target),
                    Some(sel!(revealConfig:)),
                    mtm,
                )
            };
            let file = labelled_row(mtm, &page, "Config file", Some(&path_label));
            file.addView_inGravity(&reveal, NSStackViewGravity::Trailing);

            let error = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
            error.setTextColor(Some(&NSColor::systemRedColor()));
            error.setHidden(true);
            page.addArrangedSubview(&error);
            fill_width(&page, &error);

            State {
                host,
                config_path,
                accessibility,
                screen_recording,
                menu_bar_icon,
                error,
                _target: target,
            }
        });
        GeneralPage { view: page, state }
    }

    pub(super) fn view(&self) -> &NSView {
        &self.view
    }

    /// Re-reads the permissions and `config.toml`.
    pub(super) fn refresh(&self) {
        self.state.refresh();
    }

    pub(super) fn refresh_permissions(&self) {
        self.state.refresh_permissions();
    }
}

impl State {
    fn refresh(&self) {
        self.refresh_permissions();
        match config_state(self.host.config_text()) {
            ConfigState::Valid { menu_bar_icon } => {
                self.menu_bar_icon.setEnabled(true);
                self.menu_bar_icon.setState(if menu_bar_icon {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                self.show_error(None);
            }
            ConfigState::Broken(message) => {
                self.menu_bar_icon.setEnabled(false);
                self.show_error(Some(&message));
            }
        }
    }

    fn refresh_permissions(&self) {
        let (accessibility, screen_recording) = self.host.permissions();
        self.accessibility.set(accessibility);
        self.screen_recording.set(screen_recording);
    }

    fn show_error(&self, message: Option<&str>) {
        self.error
            .setStringValue(&NSString::from_str(message.unwrap_or("")));
        self.error.setHidden(message.is_none());
    }

    fn toggle_menu_bar_icon(&self) {
        let on = self.menu_bar_icon.state() == NSControlStateValueOn;
        let saved = self.host.apply(menu_bar_icon_edit(on));
        // Show what the file says now, whether or not the save worked.
        self.refresh();
        if let Err(e) = saved {
            self.show_error(Some(&e));
        }
    }

    fn reveal_config(&self) {
        let Some(path) = reveal_target(&self.config_path) else {
            return;
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_slice(&[&*url]));
    }
}

fn open_url(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn secondary_label(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    label
}

fn separator(mtm: MainThreadMarker, page: &NSStackView) {
    let line = NSBox::new(mtm);
    line.setBoxType(NSBoxType::Separator);
    page.addArrangedSubview(&line);
    fill_width(page, &line);
}

/// A full-width row: `title` (with `detail` under it) on the left; callers add the right.
fn labelled_row(
    mtm: MainThreadMarker,
    page: &NSStackView,
    title: &str,
    detail: Option<&NSTextField>,
) -> Retained<NSStackView> {
    let left = NSStackView::new(mtm);
    left.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    left.setAlignment(NSLayoutAttribute::Leading);
    left.setSpacing(2.0);
    left.addArrangedSubview(&NSTextField::labelWithString(
        &NSString::from_str(title),
        mtm,
    ));
    if let Some(detail) = detail {
        left.addArrangedSubview(detail);
    }
    let row = NSStackView::new(mtm);
    row.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    row.setSpacing(8.0);
    row.addView_inGravity(&left, NSStackViewGravity::Leading);
    page.addArrangedSubview(&row);
    fill_width(page, &row);
    row
}

fn permission_row(
    mtm: MainThreadMarker,
    page: &NSStackView,
    target: &GeneralTarget,
    title: &str,
    detail: Option<&str>,
    needs: &str,
    open: objc2::runtime::Sel,
) -> PermissionRow {
    let detail = detail.map(|d| secondary_label(mtm, d));
    let row = labelled_row(mtm, page, title, detail.as_deref());

    let granted: Retained<NSView> =
        match NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("checkmark.circle.fill"),
            Some(&NSString::from_str("Granted")),
        ) {
            Some(image) => {
                let icon = NSImageView::imageViewWithImage(&image, mtm);
                icon.setContentTintColor(Some(&NSColor::systemGreenColor()));
                Retained::into_super(Retained::into_super(icon))
            }
            None => Retained::into_super(Retained::into_super(NSTextField::labelWithString(
                &NSString::from_str("Granted"),
                mtm,
            ))),
        };
    row.addView_inGravity(&granted, NSStackViewGravity::Trailing);

    let missing = NSStackView::new(mtm);
    missing.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    missing.setSpacing(8.0);
    missing.addArrangedSubview(&secondary_label(mtm, needs));
    // SAFETY: `target` outlives the button (see `State`).
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("Open System Settings"),
            Some(target),
            Some(open),
            mtm,
        )
    };
    missing.addArrangedSubview(&button);
    row.addView_inGravity(&missing, NSStackViewGravity::Trailing);

    let row = PermissionRow { granted, missing };
    row.set(false);
    row
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `GeneralTarget` doesn't implement
    // Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosSettingsGeneral"]
    #[ivars = Weak<State>]
    struct GeneralTarget;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for GeneralTarget {}

    impl GeneralTarget {
        // SAFETY: the signature matches a control action.
        #[unsafe(method(openAccessibility:))]
        fn open_accessibility(&self, _sender: Option<&AnyObject>) {
            open_url(ACCESSIBILITY_URL);
        }

        // SAFETY: the signature matches a control action.
        #[unsafe(method(openScreenRecording:))]
        fn open_screen_recording(&self, _sender: Option<&AnyObject>) {
            open_url(SCREEN_RECORDING_URL);
        }

        // SAFETY: the signature matches a control action.
        #[unsafe(method(toggleMenuBarIcon:))]
        fn toggle_menu_bar_icon(&self, _sender: Option<&AnyObject>) {
            if let Some(state) = self.ivars().upgrade() {
                state.toggle_menu_bar_icon();
            }
        }

        // SAFETY: the signature matches a control action.
        #[unsafe(method(revealConfig:))]
        fn reveal_config(&self, _sender: Option<&AnyObject>) {
            if let Some(state) = self.ivars().upgrade() {
                state.reveal_config();
            }
        }
    }
);

impl GeneralTarget {
    fn new(mtm: MainThreadMarker, state: Weak<State>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_config_reports_the_menu_bar_icon() {
        assert_eq!(
            config_state(Ok(String::new())),
            ConfigState::Valid {
                menu_bar_icon: true
            }
        );
        assert_eq!(
            config_state(Ok("[general]\nmenu_bar_icon = false\n".into())),
            ConfigState::Valid {
                menu_bar_icon: false
            }
        );
    }

    #[test]
    fn broken_config_says_so() {
        let ConfigState::Broken(message) = config_state(Ok("[general\n".into())) else {
            panic!("should be broken");
        };
        assert!(
            message.starts_with("config.toml has an error: "),
            "{message}"
        );
    }

    #[test]
    fn unreadable_config_says_why() {
        assert_eq!(
            config_state(Err("can't read config.toml: denied".into())),
            ConfigState::Broken("can't read config.toml: denied".into())
        );
    }

    #[test]
    fn menu_bar_switch_keeps_the_rest_of_the_file() {
        let text = "# mine\n[hint]\nalphabet = \"asdf\" # home row\n";
        let out = menu_bar_icon_edit(false).apply_to(text).unwrap();
        assert!(out.starts_with(text), "{out}");
        assert!(out.contains("[general]\nmenu_bar_icon = false\n"), "{out}");
        assert!(!Config::parse(&out).0.general.menu_bar_icon, "{out}");
        let back = menu_bar_icon_edit(true).apply_to(&out).unwrap();
        assert!(back.contains("menu_bar_icon = true"), "{back}");
    }

    #[test]
    fn menu_bar_switch_refuses_a_broken_file() {
        assert!(menu_bar_icon_edit(false).apply_to("[general\n").is_err());
    }

    #[test]
    fn paths_under_home_use_a_tilde() {
        let home = Path::new("/Users/me");
        assert_eq!(
            display_path(Path::new("/Users/me/.config/vimos/config.toml"), Some(home)),
            "~/.config/vimos/config.toml"
        );
        assert_eq!(
            display_path(Path::new("/etc/vimos.toml"), Some(home)),
            "/etc/vimos.toml"
        );
        assert_eq!(display_path(Path::new("/a/b"), None), "/a/b");
    }

    #[test]
    fn reveal_falls_back_to_the_nearest_existing_folder() {
        let dir = std::env::temp_dir();
        let missing = dir.join("vimos-no-such-dir/config.toml");
        assert_eq!(reveal_target(&missing), Some(dir.as_path()));
    }
}
