//! Removal plans.
//!
//! Every NEREUS feature that removes files works in two steps: discovery
//! builds a [`Plan`], which is inert data, and a separate executor acts on it
//! after the user agrees. Dry-run simply shows the plan and stops, so the
//! preview and the real run can never disagree about what is affected.

use std::path::PathBuf;

/// One path that a plan proposes to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    /// Absolute path of the file or directory.
    pub path: PathBuf,
    /// Disk space the item uses, in bytes.
    pub size: u64,
    /// Short human-readable group, for example "User caches".
    pub category: String,
}

/// An ordered list of items proposed for removal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Items in display order.
    pub items: Vec<PlanItem>,
}

impl Plan {
    /// Creates an empty plan.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an item.
    pub fn push(&mut self, path: PathBuf, size: u64, category: impl Into<String>) {
        self.items.push(PlanItem {
            path,
            size,
            category: category.into(),
        });
    }

    /// Total disk space of all items, in bytes.
    pub fn total_size(&self) -> u64 {
        self.items.iter().map(|item| item.size).sum()
    }

    /// Whether the plan proposes nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Sorts items by category, then by size with the largest first.
    pub fn sort(&mut self) {
        self.items.sort_by(|a, b| {
            a.category
                .cmp(&b.category)
                .then(b.size.cmp(&a.size))
                .then_with(|| a.path.cmp(&b.path))
        });
    }

    /// Appends all items of another plan.
    pub fn extend(&mut self, other: Plan) {
        self.items.extend(other.items);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_and_sorts() {
        let mut plan = Plan::new();
        plan.push("/b".into(), 10, "Logs");
        plan.push("/a".into(), 5, "Caches");
        plan.push("/c".into(), 50, "Caches");
        assert_eq!(plan.total_size(), 65);
        assert_eq!(plan.len(), 3);

        plan.sort();
        let paths: Vec<_> = plan.items.iter().map(|i| i.path.clone()).collect();
        assert_eq!(paths, ["/c", "/a", "/b"].map(PathBuf::from));
    }

    #[test]
    fn empty_plan() {
        let plan = Plan::new();
        assert!(plan.is_empty());
        assert_eq!(plan.total_size(), 0);
    }
}
