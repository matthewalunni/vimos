//! Accessibility role strings → core `Role`. `None` means "not something to hint".
use vimos_core::Role;

pub fn role_from_ax(role: &str, pressable: bool) -> Option<Role> {
    let r = match role {
        "AXButton" | "AXPopUpButton" | "AXMenuButton" | "AXDisclosureTriangle" => Role::Button,
        "AXLink" => Role::Link,
        "AXCheckBox" => Role::CheckBox,
        "AXRadioButton" => Role::RadioButton,
        "AXTab" => Role::Tab,
        "AXMenuItem" | "AXMenuBarItem" => Role::MenuItem,
        "AXRow" => Role::Row,
        "AXCell" => Role::Cell,
        "AXTextField" | "AXSearchField" | "AXComboBox" => Role::TextField,
        "AXTextArea" => Role::TextArea,
        _ if pressable => Role::Other,
        _ => return None,
    };
    Some(r)
}

/// Whether a node of this role is worth an extra round trip to ask if it can be pressed.
/// Known control roles are already actionable; images and containers never are. Inside a
/// table row nothing is asked: the row is the target, and its cells' text and groups would
/// be dropped anyway. Plain text outside rows is asked, because Messages' conversation
/// rows are pressable `AXStaticText`.
pub fn needs_press_lookup(ax_role: &str, in_row: bool) -> bool {
    const NEVER: &[&str] = &[
        "AXWindow",
        "AXToolbar",
        "AXScrollBar",
        "AXValueIndicator",
        "AXSplitter",
        "AXSplitGroup",
        "AXColumn",
        "AXList",
        "AXOutline",
        "AXTable",
        "AXScrollArea",
        "AXRadioGroup",
        "AXUnknown",
        "AXLayoutArea",
    ];
    !in_row && role_from_ax(ax_role, false).is_none() && !NEVER.contains(&ax_role)
}

/// Whether to walk a node's children. Controls and text are leaves: their children are
/// labels and icons, never separate targets.
pub fn walk_children(ax_role: &str) -> bool {
    const LEAVES: &[&str] = &[
        "AXButton",
        "AXPopUpButton",
        "AXMenuButton",
        "AXDisclosureTriangle",
        "AXCheckBox",
        "AXTextField",
        "AXSearchField",
        "AXComboBox",
        "AXStaticText",
        "AXImage",
        "AXScrollBar",
        "AXLink",
        "AXMenuItem",
    ];
    !LEAVES.contains(&ax_role)
}

/// Real controls respond to the accessibility press action. Rows, cells and generic
/// pressable groups (SwiftUI lists like Messages' conversations) often ignore it, so
/// those get a synthesized click instead.
pub fn press_first(role: Role) -> bool {
    matches!(
        role,
        Role::Button | Role::Link | Role::CheckBox | Role::RadioButton | Role::Tab | Role::MenuItem
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimos_core::Role;

    #[test]
    fn known_roles_map() {
        assert_eq!(role_from_ax("AXButton", false), Some(Role::Button));
        assert_eq!(role_from_ax("AXPopUpButton", false), Some(Role::Button));
        assert_eq!(role_from_ax("AXLink", false), Some(Role::Link));
        assert_eq!(role_from_ax("AXSearchField", false), Some(Role::TextField));
        assert_eq!(role_from_ax("AXTextArea", false), Some(Role::TextArea));
        assert_eq!(role_from_ax("AXMenuBarItem", false), Some(Role::MenuItem));
        assert_eq!(role_from_ax("AXRow", false), Some(Role::Row));
    }

    #[test]
    fn only_real_controls_use_accessibility_press() {
        assert!(press_first(Role::Button));
        assert!(press_first(Role::Link));
        assert!(press_first(Role::CheckBox));
        assert!(!press_first(Role::Row));
        assert!(!press_first(Role::Cell));
        assert!(!press_first(Role::Other));
    }

    #[test]
    fn clickable_images_and_headings_are_asked() {
        // Finder icon view items and web <img onclick> / accordion headings.
        assert!(needs_press_lookup("AXImage", false));
        assert!(needs_press_lookup("AXHeading", false));
    }

    #[test]
    fn tabs_and_editors_are_walked() {
        // Browser tabs hold a close button; rich editors (Notion, Obsidian, Gmail) hold links.
        assert!(walk_children("AXRadioButton"));
        assert!(walk_children("AXTextArea"));
    }

    #[test]
    fn images_and_containers_skip_press_lookup() {
        assert!(!needs_press_lookup("AXOutline", false));
        assert!(
            !needs_press_lookup("AXButton", false),
            "known roles never need a lookup"
        );
    }

    #[test]
    fn static_text_gets_press_lookup_outside_rows() {
        // Messages' conversation rows are pressable AXStaticText.
        assert!(needs_press_lookup("AXStaticText", false));
        // Finder's row cells are full of text; the row itself is the target.
        assert!(!needs_press_lookup("AXStaticText", true));
        assert!(!needs_press_lookup("AXGroup", true));
    }

    #[test]
    fn groups_still_get_press_lookup() {
        assert!(needs_press_lookup("AXGroup", false));
        assert!(needs_press_lookup("AXGenericElement", false));
    }

    #[test]
    fn links_are_leaves() {
        assert!(!walk_children("AXLink"));
        assert!(!walk_children("AXButton"));
    }

    #[test]
    fn rows_and_groups_are_walked() {
        assert!(walk_children("AXRow"));
        assert!(walk_children("AXGroup"));
        assert!(walk_children("AXOutline"));
    }

    #[test]
    fn pressable_group_is_other() {
        assert_eq!(role_from_ax("AXGroup", true), Some(Role::Other));
    }

    #[test]
    fn plain_group_is_none() {
        assert_eq!(role_from_ax("AXGroup", false), None);
        assert_eq!(role_from_ax("AXStaticText", false), None);
    }
}
