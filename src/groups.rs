//! Tab groups: tabs that stand side by side under one name and color, and fold away together.

use serde::{Deserialize, Serialize};

/// The colors a group can have. chrome.html holds their shades for light and dark themes.
pub const COLORS: [&str; 8] =
    ["blue", "green", "orange", "pink", "purple", "teal", "red", "gray"];

const MAX_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabGroup {
    pub id: u32,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
}

impl TabGroup {
    /// A group without a name, in the color that the fewest of the `used` ones have.
    pub fn new(id: u32, used: &[&str]) -> Self {
        let uses = |color: &&str| used.iter().filter(|u| *u == color).count();
        let color = COLORS.into_iter().min_by_key(uses).unwrap_or(COLORS[0]);
        Self { id, name: String::new(), color: color.to_string(), collapsed: false }
    }

    pub fn edit(&mut self, name: &str, color: &str) {
        self.name = name.trim().chars().take(MAX_NAME).collect();
        if COLORS.contains(&color) {
            self.color = color.to_string();
        }
    }
}

/// Puts pinned tabs first, and all tabs of a group where its first tab stands. `place` tells
/// whether a tab is pinned, and its group.
pub fn arrange(order: &mut Vec<u32>, place: impl Fn(u32) -> (bool, Option<u32>)) {
    order.sort_by_key(|id| !place(*id).0);
    let mut placed = Vec::with_capacity(order.len());
    for &id in order.iter() {
        if placed.contains(&id) {
            continue;
        }
        match place(id).1 {
            None => placed.push(id),
            group => placed.extend(order.iter().copied().filter(|t| place(*t).1 == group)),
        }
    }
    *order = placed;
}

/// Moves `members` as one block in front of `before`, or to the end when there is none.
pub fn move_block(order: &mut Vec<u32>, members: &[u32], before: Option<u32>) {
    if before.is_some_and(|b| members.contains(&b)) {
        return;
    }
    let block: Vec<u32> = order.extract_if(.., |t| members.contains(t)).collect();
    let at = before.and_then(|b| order.iter().position(|t| *t == b)).unwrap_or(order.len());
    order.splice(at..at, block);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tab 1 is pinned, tabs 20 to 29 are in group 2, tabs 30 to 39 in group 3.
    fn place(id: u32) -> (bool, Option<u32>) {
        (id == 1, Some(id / 10).filter(|g| *g > 1))
    }

    #[test]
    fn a_group_stays_together_where_its_first_tab_is() {
        let mut order = vec![5, 20, 6, 21, 1, 30, 22];
        arrange(&mut order, place);
        assert_eq!(order, [1, 5, 20, 21, 22, 6, 30]);
        let before = order.clone();
        arrange(&mut order, place);
        assert_eq!(order, before);
    }

    #[test]
    fn a_group_moves_as_a_block() {
        let mut order = vec![5, 20, 21, 6, 30, 31];
        move_block(&mut order, &[20, 21], Some(30));
        assert_eq!(order, [5, 6, 20, 21, 30, 31]);
        move_block(&mut order, &[20, 21], None);
        assert_eq!(order, [5, 6, 30, 31, 20, 21]);
        move_block(&mut order, &[20, 21], Some(21));
        assert_eq!(order, [5, 6, 30, 31, 20, 21]);
    }

    #[test]
    fn new_groups_get_the_least_used_color() {
        assert_eq!(TabGroup::new(1, &[]).color, COLORS[0]);
        assert_eq!(TabGroup::new(2, &[COLORS[0], COLORS[2]]).color, COLORS[1]);
        let mut all = COLORS.to_vec();
        all.push(COLORS[0]);
        assert_eq!(TabGroup::new(3, &all).color, COLORS[1]);
    }

    #[test]
    fn a_group_keeps_its_color_when_the_new_one_is_unknown() {
        let mut group = TabGroup::new(1, &[]);
        group.edit("  Kerja  ", "red");
        group.edit("Kerja", "red\"><b>");
        assert_eq!((group.name.as_str(), group.color.as_str()), ("Kerja", "red"));
    }
}
