pub fn tree_guides(depths: &[usize]) -> Vec<String> {
    let mut open: Vec<bool> = Vec::new();
    let mut guides = vec![String::new(); depths.len()];
    for (index, &depth) in depths.iter().enumerate().rev() {
        open.resize(depth, false);
        let guide = &mut guides[index];
        for (column, &continues) in open.iter().enumerate() {
            guide.push_str(match (column + 1 == depth, continues) {
                (true, true) => "├─",
                (true, false) => "└─",
                (false, true) => "│ ",
                (false, false) => "  ",
            });
        }
        if let Some(last) = open.last_mut() {
            *last = true;
        }
    }
    guides
}

pub fn plain_indents(depths: &[usize]) -> Vec<String> {
    depths.iter().map(|&depth| "  ".repeat(depth)).collect()
}

pub fn heading_depths(levels: impl IntoIterator<Item = u8>) -> Vec<usize> {
    let mut ancestors: Vec<u8> = Vec::new();
    levels
        .into_iter()
        .map(|level| {
            while ancestors.last().is_some_and(|&ancestor| ancestor >= level) {
                ancestors.pop();
            }
            let depth = ancestors.len();
            ancestors.push(level);
            depth
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_note_after_a_folder_ends_the_root_branch() {
        assert_eq!(tree_guides(&[0, 1, 2, 2, 1]), ["", "├─", "│ ├─", "│ └─", "└─"]);
    }

    #[test]
    fn a_closed_folder_leaves_no_line_for_its_later_cousins() {
        assert_eq!(tree_guides(&[0, 1, 2, 3, 1]), ["", "├─", "│ └─", "│   └─", "└─"]);
    }

    #[test]
    fn the_last_branch_drops_the_line_below_it() {
        assert_eq!(tree_guides(&[0, 1, 2, 2]), ["", "└─", "  ├─", "  └─"]);
    }

    #[test]
    fn several_roots_have_no_guides() {
        assert_eq!(tree_guides(&[0, 0, 1, 0]), ["", "", "└─", ""]);
    }

    #[test]
    fn plain_indents_keep_two_columns_per_level() {
        assert_eq!(plain_indents(&[0, 1, 2]), ["", "  ", "    "]);
    }

    #[test]
    fn headings_nest_under_the_nearest_higher_heading() {
        assert_eq!(heading_depths([1, 2, 3, 3, 2]), [0, 1, 2, 2, 1]);
    }

    #[test]
    fn skipped_heading_levels_nest_one_step() {
        assert_eq!(heading_depths([1, 3, 2]), [0, 1, 1]);
    }

    #[test]
    fn notes_without_a_top_heading_start_at_the_margin() {
        assert_eq!(heading_depths([2, 3, 2, 1, 2]), [0, 1, 0, 0, 1]);
    }
}
