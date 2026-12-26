use super::{Children, Selection};

// Accept exactly the spelling emitted by Path::index. Unmatched and
// out-of-bounds selectors remain pending for Fields::finish.
pub(super) fn parse_index(path: &str) -> Option<(usize, &str)> {
    let (digits, tail) = path.strip_prefix('[')?.split_once(']')?;
    if digits.starts_with('+') || (digits.starts_with('0') && digits.len() > 1) {
        return None;
    }
    Some((digits.parse().ok()?, tail))
}

pub(crate) enum Indices<'a> {
    Range(std::ops::Range<usize>),
    Sparse(std::slice::Iter<'a, (usize, usize)>),
}

impl Iterator for Indices<'_> {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        match self {
            Self::Range(range) => range.next(),
            Self::Sparse(entries) => entries.next().map(|&(_, index)| index),
        }
    }
}

impl<'a> Selection<'a> {
    pub(crate) fn indices(self, path: &str, len: usize) -> Indices<'a> {
        let Self::Indexed(cursor) = self else {
            return Indices::Range(0..len);
        };
        if !cursor.partial || cursor.covered {
            return Indices::Range(0..len);
        }
        let cursor = cursor.descend(path, false);
        if cursor.covered {
            return Indices::Range(0..len);
        }
        let Some(parent) = cursor.node else {
            return Indices::Range(0..0);
        };
        let fields = cursor.fields;
        match fields.nodes[parent].children {
            Children::Empty => Indices::Range(0..0),
            Children::One(label, _) => match parse_index(label) {
                Some((i, "")) if i < len => Indices::Range(i..i + 1),
                _ => Indices::Range(0..0),
            },
            // Dense requests already visit most items, so skip sorting.
            Children::Many(n) if n >= len.div_ceil(2) => Indices::Range(0..len),
            Children::Many(_) => {
                let entries = fields.indices.get_or_init(|| {
                    let mut indices: Vec<_> = fields
                        .edges
                        .keys()
                        .filter_map(|&(node, label)| {
                            let (index, "") = parse_index(label)? else {
                                return None;
                            };
                            Some((node, index))
                        })
                        .collect();
                    indices.sort_unstable();
                    indices
                });
                let start = entries.partition_point(|&(node, _)| node < parent);
                let end = entries.partition_point(|&pair| pair < (parent, len));
                Indices::Sparse(entries[start..end].iter())
            }
        }
    }
}
