use super::Stats;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

#[repr(align(128))]
#[derive(Default)]
struct Counters {
    expression_hits: AtomicU64,
    expression_misses: AtomicU64,
    compiled_hits: AtomicU64,
    compiled_misses: AtomicU64,
    spec_hits: AtomicU64,
    spec_misses: AtomicU64,
    schema_hits: AtomicU64,
    schema_misses: AtomicU64,
}

// Workers share a bounded number of independent cache lines. Only a
// stats snapshot needs to read more than one stripe.
const STRIPES: usize = 16;

thread_local! {
    static STRIPE: usize = {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        NEXT.fetch_add(1, Relaxed) % STRIPES
    };
}

#[derive(Default)]
pub(super) struct Metrics([OnceLock<Box<Counters>>; STRIPES]);

impl Metrics {
    #[inline]
    fn local(&self) -> &Counters {
        self.0[STRIPE.try_with(|&id| id).unwrap_or(0)].get_or_init(Box::default)
    }

    pub(super) fn hit_expression(&self) {
        self.local().expression_hits.fetch_add(1, Relaxed);
    }

    pub(super) fn miss_expression(&self) {
        self.local().expression_misses.fetch_add(1, Relaxed);
    }

    #[inline]
    pub(super) fn hit_compiled(&self) {
        self.local().compiled_hits.fetch_add(1, Relaxed);
    }

    pub(super) fn miss_compiled(&self) {
        self.local().compiled_misses.fetch_add(1, Relaxed);
    }

    #[inline]
    pub(super) fn hit_spec(&self) {
        self.local().spec_hits.fetch_add(1, Relaxed);
    }

    pub(super) fn miss_spec(&self) {
        self.local().spec_misses.fetch_add(1, Relaxed);
    }

    pub(super) fn hit_schema(&self) {
        self.local().schema_hits.fetch_add(1, Relaxed);
    }

    pub(super) fn miss_schema(&self) {
        self.local().schema_misses.fetch_add(1, Relaxed);
    }

    pub(super) fn snapshot(&self) -> Stats {
        let sum = |field: fn(&Counters) -> &AtomicU64| {
            self.0
                .iter()
                .filter_map(OnceLock::get)
                .fold(0u64, |n, stripe| {
                    n.wrapping_add(field(stripe).load(Relaxed))
                })
        };
        Stats {
            expression_hits: sum(|c| &c.expression_hits),
            expression_misses: sum(|c| &c.expression_misses),
            compiled_hits: sum(|c| &c.compiled_hits),
            compiled_misses: sum(|c| &c.compiled_misses),
            spec_hits: sum(|c| &c.spec_hits),
            spec_misses: sum(|c| &c.spec_misses),
            schema_hits: sum(|c| &c.schema_hits),
            schema_misses: sum(|c| &c.schema_misses),
        }
    }
}
