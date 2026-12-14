use std::cell::RefCell;
use std::sync::{Arc, Weak};

use super::Cached;

const SLOTS: usize = 128;
const PROBES: usize = 8;
const READERS: usize = 8;

type Slot<K, V> = (u64, Weak<Cached<K, V>>);

/// A bounded hint table per worker. Weak handles never keep rules or their
/// captured resources alive. A hash match alone never authorizes a hit.
pub(crate) struct Local<K, V>(RefCell<[Slot<K, V>; SLOTS]>);

impl<K, V> Local<K, V> {
    pub(crate) const fn new() -> Self {
        Self(RefCell::new([const { (0, Weak::new()) }; SLOTS]))
    }

    pub(super) fn remember(&self, index: usize, hash: u64, entry: &Arc<Cached<K, V>>) {
        self.0.borrow_mut()[index] = (hash, Arc::downgrade(entry));
    }

    pub(super) fn find(&self, hash: u64) -> (usize, Option<Arc<Cached<K, V>>>) {
        let slots = self.0.borrow();
        let start = hash as usize % SLOTS;
        let mut vacant = None;
        for i in 0..PROBES {
            let index = (start + i) % SLOTS;
            let (h, entry) = &slots[index];
            if *h == hash {
                return (index, entry.upgrade());
            }
            if *h == 0 {
                return (vacant.unwrap_or(index), None);
            }
            if vacant.is_none() && entry.strong_count() == 0 {
                vacant = Some(index);
            }
        }
        (vacant.unwrap_or(start), None)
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
