//! The images picked in the grid (pure).

use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Selection {
    keys: HashSet<String>,
    /// Last key toggled: where a shift-click range starts.
    anchor: Option<String>,
}

impl Selection {
    pub fn contains(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.keys.remove(key) {
            self.keys.insert(key.to_string());
        }
        self.anchor = Some(key.to_string());
    }

    /// Adds everything between the anchor and `key` in `order`.
    pub fn extend_to<'a>(&mut self, order: impl IntoIterator<Item = &'a str>, key: &str) {
        let order: Vec<&str> = order.into_iter().collect();
        let to = order.iter().position(|k| *k == key);
        let from = self
            .anchor
            .as_deref()
            .and_then(|a| order.iter().position(|k| *k == a));
        match (from, to) {
            (Some(from), Some(to)) => {
                let (lo, hi) = (from.min(to), from.max(to));
                self.keys
                    .extend(order[lo..=hi].iter().map(|k| k.to_string()));
                self.anchor = Some(key.to_string());
            }
            _ => self.toggle(key),
        }
    }
}
