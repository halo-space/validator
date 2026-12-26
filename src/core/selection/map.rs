use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap, HashSet, btree_map, hash_map};
use std::hash::{BuildHasher, Hash};
use std::ptr;

use super::{Children, Fields, Selection, Selector, segments};

const SMALL: usize = 8;

pub struct Keys<'a>(Request<'a>);

enum Request<'a> {
    All,
    One(&'a str),
    Many(&'a Fields<'a>, usize, usize),
}

impl Fields<'_> {
    fn labels(&self, parent: usize) -> impl Iterator<Item = &str> {
        let start = self.keys.partition_point(|&(node, _)| node < parent);
        let end = self.keys.partition_point(|&(node, _)| node <= parent);
        self.keys[start..end].iter().map(|&(_, label)| label)
    }
}

impl<'a> Selection<'a> {
    pub(crate) fn keys(self, field: &str) -> Keys<'a> {
        if let Self::Indexed(cursor) = self.child(field)
            && cursor.partial
            && !cursor.covered
            && let Some(parent) = cursor.node
        {
            let fields = cursor.fields;
            return Keys(match fields.nodes[parent].children {
                Children::One(label, _) => Request::One(label),
                Children::Many(count) => Request::Many(fields, parent, count),
                Children::Empty => Request::All,
            });
        }
        Keys(Request::All)
    }
}

impl<'a> Selector<'a> {
    pub fn keys(self) -> Keys<'a> {
        // Small pending batches can verify each key directly. Larger batches
        // use the shared declaration pass to amortize prefix lookups.
        if self.batch.len() <= SMALL
            && let Some(label) = segments(self.path).next()
        {
            return Keys(Request::One(label));
        }
        Keys(Request::All)
    }
}

// Specialize only when the key's Display can be inverted. The generated
// path is still matched verbatim so noncanonical spellings never pass.
trait Key: Borrow<Self::Query> {
    type Query: ?Sized + Ord + Hash;
    fn lookup<T>(text: &str, get: impl FnOnce(&Self::Query) -> Option<T>) -> Option<T>;
}

macro_rules! strings {
    ($($ty:ty),*) => {$(
        impl Key for $ty {
            type Query = str;
            fn lookup<T>(text: &str, get: impl FnOnce(&str) -> Option<T>) -> Option<T> {
                get(text)
            }
        }
    )*};
}
strings!(String, &str);

macro_rules! scalars {
    ($($ty:ty),*) => {$(
        impl Key for $ty {
            type Query = Self;
            fn lookup<T>(text: &str, get: impl FnOnce(&Self) -> Option<T>) -> Option<T> {
                get(&text.parse().ok()?)
            }
        }
    )*};
}
scalars!(
    bool, char, u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize
);

fn find<'a, K: Key, V>(
    label: &str,
    get: impl FnOnce(&K::Query) -> Option<(&'a K, &'a V)>,
) -> Option<(&'a K, &'a V)> {
    let json = label.strip_prefix('[')?.strip_suffix(']')?;
    if !json.starts_with('"') {
        return None;
    }
    if json.contains('\\') {
        K::lookup(&serde_json::from_str::<String>(json).ok()?, get)
    } else {
        K::lookup(serde_json::from_str::<&str>(json).ok()?, get)
    }
}

pub enum Entries<I: Iterator> {
    All(I),
    One(Option<I::Item>),
    Many(std::vec::IntoIter<I::Item>),
}

impl<I: Iterator> Iterator for Entries<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::All(iter) => iter.next(),
            Self::One(item) => item.take(),
            Self::Many(iter) => iter.next(),
        }
    }
}

/// Selection adapter for a derived map field.
#[doc(hidden)]
pub struct Map<'a, M>(pub &'a M);

/// Select entries while retaining the iteration order of the input.
#[doc(hidden)]
pub trait Select<I: Iterator> {
    fn select(self, keys: Keys<'_>, all: I) -> Entries<I>;
}

// Autoref fallback keeps generic and user-defined Display keys unconstrained.
impl<M, I: Iterator> Select<I> for &Map<'_, M> {
    fn select(self, _: Keys<'_>, all: I) -> Entries<I> {
        Entries::All(all)
    }
}

impl<'a, K: Key + Ord, V> Select<btree_map::Iter<'a, K, V>> for Map<'a, BTreeMap<K, V>> {
    fn select(
        self,
        keys: Keys<'_>,
        all: btree_map::Iter<'a, K, V>,
    ) -> Entries<btree_map::Iter<'a, K, V>> {
        let lookup = |label| find(label, |q| self.0.get_key_value(q));
        match keys.0 {
            Request::One(label) => Entries::One(lookup(label)),
            Request::Many(fields, parent, count) if count < self.0.len().div_ceil(2) => {
                let mut items: Vec<_> = fields.labels(parent).filter_map(lookup).collect();
                // Preserve BTreeMap error order, including numeric keys.
                items.sort_unstable_by(|a, b| a.0.cmp(b.0));
                items.dedup_by(|a, b| a.0 == b.0);
                Entries::Many(items.into_iter())
            }
            _ => Entries::All(all),
        }
    }
}

impl<'a, K: Key + Eq + Hash, V, S: BuildHasher> Select<hash_map::Iter<'a, K, V>>
    for Map<'a, HashMap<K, V, S>>
{
    fn select(
        self,
        keys: Keys<'_>,
        all: hash_map::Iter<'a, K, V>,
    ) -> Entries<hash_map::Iter<'a, K, V>> {
        let lookup = |label| find(label, |q| self.0.get_key_value(q));
        match keys.0 {
            Request::One(label) => Entries::One(lookup(label)),
            Request::Many(fields, parent, count) if count < self.0.len().div_ceil(2) => {
                let mut hits: Vec<_> = fields.labels(parent).filter_map(lookup).collect();
                order(&mut hits, all);
                Entries::Many(hits.into_iter())
            }
            _ => Entries::All(all),
        }
    }
}

// get_key_value and iter lend the same stored keys. Use identity for
// membership only: error order always comes from the map's own iterator.
fn order<'a, K, V>(hits: &mut Vec<(&'a K, &'a V)>, all: hash_map::Iter<'a, K, V>) {
    if hits.len() <= SMALL {
        // Noncanonical selectors can decode to the same key. Visit it once
        // and let the normal rendered-path check decide which spelling matches.
        hits.sort_unstable_by_key(|&(key, _)| ptr::from_ref(key));
        hits.dedup_by(|a, b| ptr::eq(a.0, b.0));
        if hits.len() < 2 {
            return;
        }
        let mut next = 0;
        for (key, _) in all {
            if let Some(i) = hits[next..].iter().position(|&(k, _)| ptr::eq(k, key)) {
                hits.swap(next, next + i);
                next += 1;
                // The last remaining hit is necessarily last in map order.
                if next + 1 == hits.len() {
                    break;
                }
            }
        }
    } else {
        let mut pending: HashSet<_> = hits.drain(..).map(|(key, _)| ptr::from_ref(key)).collect();
        for (key, value) in all {
            if pending.remove(&ptr::from_ref(key)) {
                hits.push((key, value));
                if pending.is_empty() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeMap, HashMap, Map, Select};
    use crate::core::{Context, Fields};

    #[test]
    fn sparse_selection_visits_only_matching_entries() {
        let tree: BTreeMap<_, _> = (0..1000).map(|i| (i, i)).collect();
        let hash: HashMap<_, _> = tree.clone().into_iter().collect();
        let fields =
            Fields::new([r#"m["99"]"#, r#"m["2"]"#, r#"m["2"].x"#, r#"m["1001"]"#]).with_keys();
        let ctx = Context::partial(&fields);
        assert!(
            Map(&tree)
                .select(ctx.keys("m"), tree.iter())
                .map(|(&k, _)| k)
                .eq([2, 99])
        );
        assert!(
            Map(&hash)
                .select(ctx.keys("m"), hash.iter())
                .map(|(k, _)| k)
                .eq(hash.keys().filter(|&&k| k == 2 || k == 99))
        );
        for count in [2, 8, 9, 24] {
            let mut paths: Vec<_> = (0..count).map(|k| format!(r#"m["{k}"]"#)).collect();
            paths.push(r#"m["01"]"#.into());
            let fields = Fields::new(paths.iter().map(String::as_str)).with_keys();
            let ctx = Context::partial(&fields);
            assert!(
                Map(&hash)
                    .select(ctx.keys("m"), hash.iter())
                    .map(|(k, _)| k)
                    .eq(hash.keys().filter(|&&k| k < count))
            );
        }
        let single = Fields::new([r#"m["3"]"#]);
        let ctx = Context::partial(&single);
        assert!(
            Map(&hash)
                .select(ctx.keys("m"), hash.iter())
                .map(|(&k, _)| k)
                .eq([3])
        );
        let absent = Fields::new([r#"m["3000"]"#]);
        let ctx = Context::partial(&absent);
        assert_eq!(Map(&hash).select(ctx.keys("m"), hash.iter()).count(), 0);
    }
}
