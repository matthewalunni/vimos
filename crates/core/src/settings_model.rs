//! What the Settings window shows, kept apart from AppKit so it can be tested.

/// A page of the Settings window, in sidebar order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageId {
    #[default]
    General,
    Hint,
    Scroll,
    Visual,
    Grid,
}

impl PageId {
    /// Every page, in sidebar order.
    pub const ALL: [PageId; 5] = [
        PageId::General,
        PageId::Hint,
        PageId::Scroll,
        PageId::Visual,
        PageId::Grid,
    ];

    /// The page's name in the sidebar and at the top of the page.
    pub fn title(self) -> &'static str {
        match self {
            PageId::General => "General",
            PageId::Hint => "Hint",
            PageId::Scroll => "Scroll",
            PageId::Visual => "Visual",
            PageId::Grid => "Grid",
        }
    }

    /// The page's sidebar row.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The page at sidebar row `row`, if there is one.
    pub fn from_index(row: usize) -> Option<PageId> {
        PageId::ALL.get(row).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_order_and_titles() {
        let titles: Vec<_> = PageId::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(titles, ["General", "Hint", "Scroll", "Visual", "Grid"]);
    }

    #[test]
    fn rows_round_trip() {
        for (row, page) in PageId::ALL.iter().enumerate() {
            assert_eq!(page.index(), row);
            assert_eq!(PageId::from_index(row), Some(*page));
        }
        assert_eq!(PageId::from_index(PageId::ALL.len()), None);
    }

    #[test]
    fn defaults_to_general() {
        assert_eq!(PageId::default(), PageId::General);
    }
}
