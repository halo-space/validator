use std::cell::RefCell;
use std::sync::{Arc, Weak};

use super::Cached;

const INITIAL: usize = 128;
const LIMIT: usize = 1024;
const PROBES: usize = 8;
const READERS: usize = 32;

type Slot<K, V> = (u64, Weak<Cached<K, V>>);

/// A bounded hint table per worker. Weak handles never keep rules or their
/// captured resources alive. A hash match alone never authorizes a hit.
pub(crate) struct Local<K, V>(RefCell<Vec<Slot<K, V>>>);

impl<K, V> Local<K, V> {
    pub(crate) const fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }

    pub(super) fn remember(&self, index: Option<usize>, hash: u64, entry: &Arc<Cached<K, V>>) {
        let mut slots = self.0.borrow_mut();
        // Grow only on a shared hit with a full probe window. Cold misses
        // and churn through expired weak handles do not grow the table.
        let index = index.unwrap_or_else(|| {
            let size = (slots.len() * 2).max(INITIAL);
            // Hints are disposable. Refill on demand outside the shared lock.
            slots.clear();
            slots.resize_with(size, || (0, Weak::new()));
            hash as usize & (size - 1)
        });
        slots[index] = (hash, Arc::downgrade(entry));
    }

    #[inline]
    pub(super) fn find(&self, hash: u64) -> (Option<usize>, Option<Arc<Cached<K, V>>>) {
        let slots = self.0.borrow();
        if slots.is_empty() {
            return (None, None);
        }
        let mask = slots.len() - 1;
        let start = hash as usize & mask;
        for i in 0..PROBES {
            let index = (start + i) & mask;
            let (h, entry) = &slots[index];
            if *h == hash {
                return (Some(index), entry.upgrade());
            }
            if *h == 0 {
                return (Some(index), None);
            }
        }
        // Inspect reference counts only on a full window. An ordinary hit
        // need not touch any of the unrelated entries it probed past.
        let vacant = (0..PROBES)
            .map(|i| (start + i) & mask)
            .find(|&i| slots[i].1.strong_count() == 0);
        (vacant.or((slots.len() == LIMIT).then_some(start)), None)
    }
}

// Spreading Weak::upgrade across a few reference counts avoids contending
// on a single Arc for a hot rule. All handles share one value and LRU stamp.
// Allocate extra handles only when other workers have remembered the key.
#[derive(Debug)]
pub(super) struct Readers<K, V> {
    pub(super) first: Arc<Cached<K, V>>,
    extra: Vec<Arc<Cached<K, V>>>,
    next: usize,
}

impl<K, V> Readers<K, V> {
    pub(super) fn new(first: Arc<Cached<K, V>>) -> Self {
        Self {
            first,
            extra: Vec::new(),
            next: 0,
        }
    }

    pub(super) fn acquire(&mut self) -> &Arc<Cached<K, V>> {
        if Arc::weak_count(&self.first) == 0 {
            return &self.first;
        }
        if self.extra.len() + 1 < READERS {
            self.extra.push(Arc::new(Cached {
                shared: self.first.shared.clone(),
            }));
            return self.extra.last().unwrap();
        }
        self.next = (self.next + 1) % READERS;
        if self.next == 0 {
            &self.first
        } else {
            &self.extra[self.next - 1]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_windows_grow_on_demand_and_stop_at_the_limit() {
        let local = Local::new();
        let live = Cached::new(1, 0, 0, 0);
        assert!(local.0.borrow().is_empty());
        // Every hint starts in the same slot, including after growth.
        for i in 1..=64 {
            let hash = i * LIMIT as u64 + 1;
            let (index, hit) = local.find(hash);
            assert!(hit.is_none());
            local.remember(index, hash, &live);
            assert!(Arc::ptr_eq(&local.find(hash).1.unwrap(), &live));
            assert!(local.0.borrow().len() <= LIMIT);
        }
        assert_eq!(local.0.borrow().len(), LIMIT);
        drop(live);
        assert!(local.find(64 * LIMIT as u64 + 1).1.is_none());
    }

    #[test]
    fn dead_hints_are_reused_before_growing() {
        let local = Local::new();
        for i in 1..=64 {
            let hash = i * LIMIT as u64 + 1;
            let (index, _) = local.find(hash);
            local.remember(index, hash, &Cached::new(1, i, i, 0));
        }
        assert_eq!(local.0.borrow().len(), INITIAL);
    }
}
