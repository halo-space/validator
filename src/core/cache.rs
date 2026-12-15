mod local;

pub(crate) use local::Local;
use local::Readers;

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::hash::{BuildHasher, Hash, RandomState};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};
use std::thread::LocalKey;

pub(crate) const CAPACITY: usize = 256;
const REMOVED: u64 = u64::MAX;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One capacity and one LRU order across all workers. Compiled rules may
/// reuse a local weak handle. Misses and admission use the shared index.
#[derive(Debug)]
pub(crate) struct Cache<K, V> {
    id: u64,
    capacity: usize,
    hash: RandomState,
    clock: Clock,
    evicting: AtomicBool,
    multiple: AtomicBool,
    entries: Mutex<Entries<K, V>>,
}

// Keep the frequently written counter off the cache line used by lookups.
#[derive(Debug, Default)]
#[repr(align(128))]
struct Clock(AtomicU64);

#[derive(Debug)]
struct Entries<K, V> {
    values: HashMap<K, Readers<K, V>>,
    queue: VecDeque<Pending<K, V>>,
    promoted: BinaryHeap<Pending<K, V>>,
}

#[derive(Debug)]
struct Entry<K, V> {
    owner: u64,
    key: K,
    value: V,
    last: AtomicU64,
}

/// A reader handle. Eviction invalidates lookup without revoking existing users.
#[derive(Debug)]
pub(crate) struct Cached<K, V> {
    shared: Arc<Entry<K, V>>,
}

impl<K, V> Cached<K, V> {
    fn new(owner: u64, key: K, value: V, tick: u64) -> Arc<Self> {
        Arc::new(Self {
            shared: Arc::new(Entry {
                owner,
                key,
                value,
                last: AtomicU64::new(tick),
            }),
        })
    }
}

#[derive(Debug)]
struct Pending<K, V> {
    tick: u64,
    entry: Arc<Entry<K, V>>,
}

impl<K, V> PartialEq for Pending<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.tick == other.tick
    }
}
impl<K, V> Eq for Pending<K, V> {}
impl<K, V> Ord for Pending<K, V> {
    fn cmp(&self, other: &Self) -> Ordering {
        other.tick.cmp(&self.tick)
    }
}
impl<K, V> PartialOrd for Pending<K, V> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<K, V> std::ops::Deref for Cached<K, V> {
    type Target = V;
    fn deref(&self) -> &V {
        &self.shared.value
    }
}

impl<K: Clone + Eq + Hash, V> Cache<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            id: NEXT_ID.fetch_add(1, Relaxed),
            hash: RandomState::new(),
            clock: Clock::default(),
            evicting: AtomicBool::new(false),
            multiple: AtomicBool::new(false),
            entries: Mutex::new(Entries {
                values: HashMap::new(),
                queue: VecDeque::new(),
                promoted: BinaryHeap::new(),
            }),
        }
    }

    fn touch(&self, entry: &Cached<K, V>) -> bool {
        // A single live key is already the most recent entry.
        if !self.multiple.load(Relaxed) {
            return entry.shared.last.load(Relaxed) != REMOVED;
        }
        let tick = self.clock.0.fetch_add(1, Relaxed);
        entry.shared.last.fetch_max(tick, Relaxed) != REMOVED
    }

    #[inline]
    pub(crate) fn get_local<Q>(
        &self,
        key: &Q,
        hint: impl Hash,
        local: &'static LocalKey<Local<K, V>>,
    ) -> Option<Arc<Cached<K, V>>>
    where
        K: Borrow<Q> + 'static,
        V: 'static,
        Q: Eq + Hash + ?Sized,
    {
        if self.capacity == 0 {
            return None;
        }
        let hash = self.hash.hash_one(hint) | (1 << 63);
        let (slot, candidate) = local.try_with(|cells| cells.find(hash)).unwrap_or_default();
        if let Some(entry) = candidate
            && entry.shared.owner == self.id
            && entry.shared.key.borrow() == key
            && !self.evicting.load(Relaxed)
            && self.touch(&entry)
        {
            return Some(entry);
        }
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let entry = entries.values.get_mut(key)?.acquire().clone();
        self.touch(&entry);
        drop(entries);
        let _ = local.try_with(|cells| cells.remember(slot, hash, &entry));
        Some(entry)
    }

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<Arc<Cached<K, V>>>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        if self.capacity == 0 {
            return None;
        }
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let entry = &entries.values.get(key)?.first;
        self.touch(entry);
        Some(entry.clone())
    }

    pub(crate) fn insert(&self, key: K, value: V) -> Arc<Cached<K, V>> {
        if self.capacity == 0 {
            return Cached::new(self.id, key, value, REMOVED);
        }
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(readers) = entries.values.get(&key) {
            let entry = &readers.first;
            self.touch(entry);
            return entry.clone();
        }
        if entries.values.len() == self.capacity {
            // Route new local readers through the mutex until the head is stable.
            self.evicting.store(true, Relaxed);
            entries.evict();
            self.evicting.store(false, Relaxed);
        }
        if entries.values.len() == 1 {
            self.multiple.store(true, Relaxed);
        }
        let tick = self.clock.0.fetch_add(1, Relaxed);
        let entry = Cached::new(self.id, key.clone(), value, tick);
        entries.values.insert(key, Readers::new(entry.clone()));
        entries.queue.push_back(Pending {
            tick,
            entry: entry.shared.clone(),
        });
        entry
    }
}

impl<K: Eq + Hash, V> Entries<K, V> {
    // Admissions arrive in timestamp order. Untouched entries can be
    // evicted in O(1). Only entries promoted by hits need heap ordering.
    // Each entry has one lower bound in exactly one of the two queues.
    fn evict(&mut self) {
        loop {
            let mut oldest = match (self.queue.front(), self.promoted.peek()) {
                (Some(a), Some(b)) if b.tick < a.tick => self.promoted.pop().unwrap(),
                (Some(_), _) => self.queue.pop_front().unwrap(),
                (None, _) => self.promoted.pop().expect("full cache has an LRU head"),
            };
            // Invalidate retained handles for lookup, not for execution.
            match oldest
                .entry
                .last
                .compare_exchange(oldest.tick, REMOVED, Relaxed, Relaxed)
            {
                Ok(_) => {
                    self.values.remove(&oldest.entry.key);
                    return;
                }
                Err(latest) => {
                    oldest.tick = latest;
                    self.promoted.push(oldest);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_entry_at_capacity() {
        let cache = Cache::new(2);
        cache.insert("first", 1);
        cache.insert("second", 2);
        assert_eq!(cache.get(&"first").map(|v| **v), Some(1));
        cache.insert("third", 3);

        assert_eq!(cache.entries.lock().unwrap().values.len(), 2);
        assert_eq!(cache.get(&"first").map(|v| **v), Some(1));
        assert_eq!(cache.get(&"second").map(|v| **v), None);
        assert_eq!(cache.get(&"third").map(|v| **v), Some(3));
    }

    #[test]
    fn cold_rotation_needs_no_heap_and_promotions_keep_lru_order() {
        let cache = Cache::new(3);
        for key in 0..512 {
            cache.insert(key, key);
        }
        {
            let state = cache.entries.lock().unwrap();
            assert_eq!(state.queue.len(), 3);
            assert_eq!(state.promoted.capacity(), 0);
        }
        // All queue heads are stale. Their access order is 511, 509, 510.
        for key in [511, 509, 510] {
            cache.get(&key).unwrap();
        }
        cache.insert(512, 512);
        assert!(cache.get(&511).is_none());
        // Re-promote the heap head past the next admission.
        cache.get(&509).unwrap();
        cache.insert(513, 513);
        assert!(cache.get(&510).is_none());
        cache.insert(514, 514);
        assert!(cache.get(&512).is_none());
        assert!(cache.get(&509).is_some());
    }

    #[test]
    fn racing_inserts_reuse_the_first_result() {
        let cache = Cache::new(2);
        cache.insert("first", 1);
        cache.insert("second", 2);
        assert_eq!(**cache.insert("first", 3), 1);
        cache.insert("third", 4);

        assert_eq!(cache.get(&"first").map(|v| **v), Some(1));
        assert_eq!(cache.get(&"second").map(|v| **v), None);
    }

    #[test]
    fn zero_capacity_never_stores_entries() {
        let cache = Cache::new(0);
        cache.insert("first", 1);

        assert_eq!(cache.entries.lock().unwrap().values.len(), 0);
        assert_eq!(cache.get(&"first").map(|v| **v), None);
    }

    thread_local! {
        static LOCAL: Local<usize, usize> = const { Local::new() };
    }

    #[test]
    fn local_hits_preserve_exact_lru_even_when_all_hints_collide() {
        let cache = Cache::new(4);
        let mut expected = Vec::new();
        let mut held = Vec::new();
        for i in 0..800 {
            let key = (i * 7 + i / 4) % 9;
            let result = cache.get_local(&key, 0, &LOCAL);
            let previous = expected
                .iter()
                .position(|&(k, _)| k == key)
                .map(|n| expected.remove(n));
            assert_eq!(result.map(|item| **item), previous.map(|(_, v)| v));
            let entry = cache.insert(key, i);
            assert_eq!(**entry, previous.map_or(i, |(_, v)| v));
            expected.push((key, **entry));
            if expected.len() > 4 {
                expected.remove(0);
            }
            held.push(entry);
            let state = cache.entries.lock().unwrap();
            assert_eq!(state.values.len(), expected.len());
            assert_eq!(state.queue.len() + state.promoted.len(), expected.len());
            assert!(expected.iter().all(|(k, _)| state.values.contains_key(k)));
        }
    }

    #[test]
    fn worker_hints_do_not_retain_dropped_values() {
        let cache = Cache::new(1);
        cache.insert(7, 11);
        let entry = cache.get_local(&7, 7, &LOCAL).unwrap();
        let weak = Arc::downgrade(&entry.shared);
        drop(entry);
        drop(cache);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn worker_hit_promotes_its_entry_before_eviction() {
        let cache = Cache::new(2);
        cache.insert(1, 10);
        let retained = cache.get_local(&1, 1, &LOCAL).unwrap();
        cache.insert(2, 20);
        assert_eq!(**cache.get_local(&1, 1, &LOCAL).unwrap(), 10);
        cache.insert(3, 30);
        assert!(cache.get(&2).is_none());
        cache.insert(4, 40);
        assert!(cache.get_local(&1, 1, &LOCAL).is_none());
        assert_eq!(**retained, 10);
    }
}
