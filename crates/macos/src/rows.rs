//! Decisions for moving the selection in row lists (Finder's file list, sidebars, tables),
//! kept pure so they can be tested without the Accessibility API.
use vimos_core::Edge;

/// Roles whose rows can be selected through `AXRows` / `AXSelectedRows`.
pub fn is_row_container(ax_role: &str) -> bool {
    matches!(ax_role, "AXOutline" | "AXTable")
}

/// How many rows `d`/`u` move: half of what's on screen, at least one.
pub fn half_page_rows(visible_rows: usize) -> usize {
    (visible_rows / 2).max(1)
}

/// Rows to try for `gg`/`G`, nearest the edge first. A list can start or end with a row
/// that can't be selected (Finder's list starts with one), so try a few inward.
pub fn edge_candidates(row_count: usize, edge: Edge, tries: usize) -> Vec<usize> {
    let n = tries.min(row_count);
    match edge {
        Edge::Top => (0..n).collect(),
        Edge::Bottom => (row_count - n..row_count).rev().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_and_tables_are_row_containers() {
        assert!(is_row_container("AXOutline"));
        assert!(is_row_container("AXTable"));
        assert!(!is_row_container("AXList"));
        assert!(!is_row_container("AXWebArea"));
        assert!(!is_row_container("AXTextArea"));
    }

    #[test]
    fn half_page_is_half_the_visible_rows() {
        assert_eq!(half_page_rows(17), 8);
        assert_eq!(half_page_rows(20), 10);
    }

    #[test]
    fn half_page_moves_at_least_one_row() {
        assert_eq!(half_page_rows(0), 1);
        assert_eq!(half_page_rows(1), 1);
    }

    #[test]
    fn edge_candidates_walk_inward_from_the_edge() {
        assert_eq!(edge_candidates(81, Edge::Top, 3), vec![0, 1, 2]);
        assert_eq!(edge_candidates(81, Edge::Bottom, 3), vec![80, 79, 78]);
    }

    #[test]
    fn edge_candidates_stop_at_the_list_size() {
        assert_eq!(edge_candidates(2, Edge::Top, 5), vec![0, 1]);
        assert_eq!(edge_candidates(2, Edge::Bottom, 5), vec![1, 0]);
        assert!(edge_candidates(0, Edge::Top, 5).is_empty());
    }
}
