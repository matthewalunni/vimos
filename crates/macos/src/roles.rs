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

/// Real controls respond to the accessibility press action. Rows, cells and generic
/// pressable groups (SwiftUI lists like Messages' conversations) often ignore it, so
/// those get a synthesized click instead.
pub fn press_first(role: Role) -> bool {
    matches!(role, Role::Button | Role::Link | Role::CheckBox | Role::RadioButton | Role::Tab | Role::MenuItem)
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
    fn pressable_group_is_other() {
        assert_eq!(role_from_ax("AXGroup", true), Some(Role::Other));
    }

    #[test]
    fn plain_group_is_none() {
        assert_eq!(role_from_ax("AXGroup", false), None);
        assert_eq!(role_from_ax("AXStaticText", false), None);
    }
}
