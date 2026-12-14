use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Mutex;

pub(crate) const CAPACITY: usize = 256;

/// A hit and its LRU promotion share one short critical section.
/// Parsing and compilation always happen outside the lock.
#[derive(Debug)]
pub(crate) struct Cache<K, V>(Mutex<Entries<K, V>>);

impl<K: Clone + Eq + Hash, V: Clone> Cache<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self(Mutex::new(Entries::new(capacity)))
    }

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }

    /// Another thread may have populated this key while the caller was compiling.
    pub(crate) fn insert(&self, key: K, value: V) -> V {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = entries.get(&key) {
            return existing.clone();
        }
        entries.insert(key, value.clone());
        value
    }
}

#[derive(Debug)]
struct Entries<K, V> {
    capacity: usize,
    values: HashMap<K, usize>,
    entries: Vec<Option<Entry<K, V>>>,
    free: Vec<usize>,
    head: Option<usize>,
    tail: Option<usize>,
}

#[derive(Debug)]
struct Entry<K, V> {
    key: K,
    value: V,
    previous: Option<usize>,
    next: Option<usize>,
}

impl<K, V> Entries<K, V>
where
    K: Clone + Eq + Hash,
{
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            values: HashMap::new(),
            entries: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
        }
    }

    fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let index = *self.values.get(key)?;
        self.move_to_tail(index);
        self.entries[index].as_ref().map(|entry| &entry.value)
    }

    fn insert(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            return;
        }

        if self.values.len() == self.capacity {
            self.remove_head();
        }

        let index = self.free.pop().unwrap_or_else(|| {
            self.entries.push(None);
            self.entries.len() - 1
        });
        self.entries[index] = Some(Entry {
            key: key.clone(),
            value,
            previous: self.tail,
            next: None,
        });
        if let Some(tail) = self.tail {
            self.entries[tail]
                .as_mut()
                .expect("cache tail must reference an entry")
                .next = Some(index);
        } else {
            self.head = Some(index);
        }
        self.tail = Some(index);
        self.values.insert(key, index);
    }

    fn move_to_tail(&mut self, index: usize) {
        if self.tail == Some(index) {
            return;
        }

        let (previous, next) = {
            let entry = self.entries[index]
                .as_ref()
                .expect("cache index must reference an entry");
            (entry.previous, entry.next)
        };
        if let Some(previous) = previous {
            self.entries[previous]
                .as_mut()
                .expect("cache previous index must reference an entry")
                .next = next;
        } else {
            self.head = next;
        }
        if let Some(next) = next {
            self.entries[next]
                .as_mut()
                .expect("cache next index must reference an entry")
                .previous = previous;
        }

        let tail = self.tail;
        let entry = self.entries[index]
            .as_mut()
            .expect("cache index must reference an entry");
        entry.previous = tail;
        entry.next = None;
        if let Some(tail) = tail {
            self.entries[tail]
                .as_mut()
                .expect("cache tail must reference an entry")
                .next = Some(index);
        }
        self.tail = Some(index);
    }

    fn remove_head(&mut self) {
        let Some(index) = self.head else {
            return;
        };
        let entry = self.entries[index]
            .take()
            .expect("cache head must reference an entry");
        self.head = entry.next;
        if let Some(next) = entry.next {
            self.entries[next]
                .as_mut()
                .expect("cache next index must reference an entry")
                .previous = None;
        } else {
            self.tail = None;
        }
        self.values.remove(&entry.key);
        self.free.push(index);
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
        assert_eq!(cache.get(&"first"), Some(1));
        cache.insert("third", 3);

        assert_eq!(cache.0.lock().unwrap().values.len(), 2);
        assert_eq!(cache.get(&"first"), Some(1));
        assert_eq!(cache.get(&"second"), None);
        assert_eq!(cache.get(&"third"), Some(3));
    }

    #[test]
    fn racing_inserts_reuse_the_first_result() {
        let cache = Cache::new(2);
        cache.insert("first", 1);
        cache.insert("second", 2);
        assert_eq!(cache.insert("first", 3), 1);
        cache.insert("third", 4);

        assert_eq!(cache.get(&"first"), Some(1));
        assert_eq!(cache.get(&"second"), None);
    }

    #[test]
    fn zero_capacity_never_stores_entries() {
        let cache = Cache::new(0);
        cache.insert("first", 1);

        assert_eq!(cache.0.lock().unwrap().values.len(), 0);
        assert_eq!(cache.get(&"first"), None);
    }
}
