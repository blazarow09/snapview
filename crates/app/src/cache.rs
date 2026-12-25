//! Decoded images kept in memory, within a budget.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub struct Cache<T> {
    budget: usize,
    entries: HashMap<PathBuf, (T, usize)>,
    /// Did not fit next to more important ones; not worth decoding again until the view moves on.
    refused: HashSet<PathBuf>,
}

impl<T> Cache<T> {
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            entries: HashMap::new(),
            refused: HashSet::new(),
        }
    }

    pub fn get(&self, path: &Path) -> Option<&T> {
        self.entries.get(path).map(|(value, _)| value)
    }

    pub fn insert(&mut self, path: PathBuf, value: T, bytes: usize) {
        self.entries.insert(path, (value, bytes));
    }

    pub fn retain(&mut self, keep: impl Fn(&Path, &T) -> bool) {
        self.entries.retain(|path, (value, _)| keep(path, value));
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.values().map(|(value, _)| value)
    }

    /// To be called when another image is opened.
    pub fn forget_refusals(&mut self) {
        self.refused.clear();
    }

    /// Drops what is not in `ranking`, then the least important until the budget is met.
    /// The first of the ranking always stays. Returns the ranked paths worth decoding.
    pub fn trim(&mut self, ranking: &[PathBuf]) -> Vec<PathBuf> {
        self.entries.retain(|path, _| ranking.contains(path));
        let mut total: usize = self.entries.values().map(|(_, bytes)| bytes).sum();
        for path in ranking.iter().skip(1).rev() {
            if total <= self.budget {
                break;
            }
            if let Some((_, bytes)) = self.entries.remove(path) {
                total -= bytes;
                self.refused.insert(path.clone());
            }
        }
        ranking
            .iter()
            .filter(|path| !self.entries.contains_key(*path) && !self.refused.contains(*path))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn keeps_to_the_budget_without_asking_again() {
        let mut cache = Cache::new(100);
        let ranking = paths(&["open", "next", "previous"]);
        assert_eq!(cache.trim(&ranking), ranking);
        cache.insert("open".into(), 1, 60);
        cache.insert("next".into(), 2, 30);
        cache.insert("previous".into(), 3, 30);
        assert_eq!(cache.trim(&ranking), paths(&[]));
        assert!(
            cache.get(Path::new("next")).is_some() && cache.get(Path::new("previous")).is_none()
        );

        cache.forget_refusals();
        assert_eq!(cache.trim(&paths(&["next", "later"])), paths(&["later"]));
        assert!(cache.get(Path::new("open")).is_none());
    }

    #[test]
    fn the_open_image_stays_however_large() {
        let mut cache = Cache::new(10);
        cache.insert("open".into(), 1, 500);
        assert_eq!(cache.trim(&paths(&["open", "next"])), paths(&["next"]));
        cache.insert("next".into(), 2, 5);
        assert_eq!(cache.trim(&paths(&["open", "next"])), paths(&[]));
        assert_eq!(cache.values().count(), 1);
    }
}
