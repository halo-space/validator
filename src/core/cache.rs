use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

pub(crate) const CAPACITY: usize = 256;

#[derive(Debug)]
pub(crate) struct Cache<K, V> {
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

impl<K, V> Cache<K, V>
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

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.values
            .get(key)
            .and_then(|index| self.entries.get(*index))
            .and_then(Option::as_ref)
            .map(|entry| &entry.value)
    }

    pub(crate) fn touch<Q>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        if let Some(index) = self.values.get(key).copied() {
            self.move_to_tail(index);
        }
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            return;
        }

        if let Some(index) = self.values.get(&key).copied() {
            self.entries[index]
                .as_mut()
                .expect("cache index must reference an entry")
                .value = value;
            self.touch(&key);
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

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.values.len()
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
        let mut cache = Cache::new(2);
        cache.insert("first", 1);
        cache.insert("second", 2);
        cache.touch(&"first");
        cache.insert("third", 3);

        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(&"first"), Some(&1));
        assert_eq!(cache.get(&"second"), None);
        assert_eq!(cache.get(&"third"), Some(&3));
    }

    #[test]
    fn updating_an_entry_keeps_it_most_recent() {
        let mut cache = Cache::new(2);
        cache.insert("first", 1);
        cache.insert("second", 2);
        cache.insert("first", 3);
        cache.insert("third", 4);

        assert_eq!(cache.get(&"first"), Some(&3));
        assert_eq!(cache.get(&"second"), None);
    }

    #[test]
    fn zero_capacity_never_stores_entries() {
        let mut cache = Cache::new(0);
        cache.insert("first", 1);

        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get(&"first"), None);
    }
}
