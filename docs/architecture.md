# Architecture

[中文](architecture.zh-CN.md)

## Design Note: Reflection

This project is under active initial development and does not preserve legacy
APIs or configuration spellings. When a type name, rule name, or API boundary
is incorrect, the implementation replaces it directly instead of adding
compatibility aliases, deprecated wrappers, or fallback parsing. A proposed
compatibility patch is treated as a signal to re-examine the underlying
architecture first.

Go validators can lean on language-level runtime reflection to inspect struct
fields, field types, and field values. Rust does not currently provide an
equivalent built-in reflection model for ordinary structs. Existing ecosystem
options require users to derive an additional reflection trait before a library
can inspect fields at runtime.

For that reason, `validator` keeps the user-facing API centered on
`#[derive(Validate)]` and lets the derive macro generate the small amount of
field metadata and access code needed by the validation engine. This avoids
requiring users to derive a separate reflection trait while keeping rule
execution, `Value` dispatch, errors, and i18n centralized.
Generated access remains selective: direct fields and complete nested targets
are emitted only when a validation attribute actually references them.

This layer is intentionally an internal implementation detail. If Rust gains a
stable reflection story, or a reflection crate becomes mature enough to hide
cleanly behind `validator`, the field-access layer can be reworked to use that
reflection backend without changing the validation DSL.

The replacement boundary is deliberately narrow: a future reflection or `facet`
backend may replace how validator discovers fields and reads field values, but
it must not replace the public `#[validate(...)]` DSL, rule registry, `Value` /
`Kind` semantics, `Error` / `FieldError` model, Schema rule semantics, or i18n
rendering. In other words, reflection is only a field-access backend, not a new
validation engine.


## Field name mapping

Derive computes serialization names at compile time and stores metadata sorted by Rust name. Function pointers link nested types without expanding recursive collections. Selection and rule access use Rust paths. Each nested scope carries the metadata of the type being checked. Custom rules, callbacks and field errors resolve names from this shared traversal while it still distinguishes a map key from its value. The resolver uses static child metadata for callback paths extending beyond the active scope.

Derive diagnoses duplicate local names. Const evaluation checks static names across flattened records. The enclosing object checks dynamic keys in a temporary hash table before
running rules. A directly flattened record can reuse that check through
its traversal context. A wrapped enum payload has its own key space and
checks its keys independently. The table does not survive the check or
cross an await point. Even a single-key selection checks the full object
for collisions.

## Enum dispatch

The derive macro compiles a named struct and a variant through the same record generator. A borrowed match selects the active variant for rule evaluation, field access and selector lookup. Matching adds a Rust path segment without spending a nested-value depth level. Enum metadata describes how each variant maps to an external tag, a content key or an inline payload. The path renderer consumes a tuple position once, leaving any subsequent array or map indices intact.

## Configuration and extension boundary

`Validator` owns validation execution and runtime caches. `Config` owns rules,
aliases, and providers. Reusable rule bundles implement `Provider`, which lives
in `rule/provider.rs`; the public names stay short as `Config` and `Provider`.

```rust
use halo::validator::prelude::*;

let config = Config::default()
    .provider(MyProvider)?
    .alias("username", "required,length(min=3)")?;
let validator = Validator::from(config);
```

Use `Validator::with_schema(config.bind(schema))` to keep the configured rules, providers and cache settings. Passing a schema directly uses the default configuration.

Configurations share one immutable table of stateless built-in rules and
parsed aliases. Each configuration registers its own regex cache, custom
rules, provider entries and aliases. Duplicate checks cover both tables.
The first successful initialization publishes the complete built-in table.
Later constructors skip registration of shared rules.

The registry binds each built-in to a concrete handler. Execution awaits
its future directly. Custom rules registered through the public API still
use dynamic dispatch and boxed futures. Parameter preflight uses a separate
metadata interface. Conditions that read sibling values and custom rules
run their preflight on each applicable call.

Use `Config::cache(capacity)` to configure the shared capacity for expression,
group, spec, Schema and regex caches without exposing internal cache types.

`expression_cache(...)`, `compiled_cache(...)`, `spec_cache(...)`, and
`schema_cache(...)` configure capacities independently. `Validator::stats()`
returns cache hit and miss counters. Built-in format and network rules are
controlled by the `format` and `network` features, which are enabled by
default; use `--no-default-features` for a smaller build.

A validator binds one schema. A zero capacity disables tree caching. Any positive capacity retains the first successfully compiled tree. Expression, group, spec and regex caches evict the least recently used entry.

A regex binding keeps one shared slot for its pattern. Preflight compiles
the pattern once outside the cache lock. A hot check reads that slot directly.
Eviction affects subsequent bindings. An existing plan keeps its own slot
alive, even after the validator is dropped. With `cache(0)`, each binding
receives a private slot. Retained plans can therefore hold more patterns
than the configured cache capacity.

The two bounds of a single `length` or `range` rule share one length read.
Text lengths count Unicode scalar values by default. When `length` specifies
a unit, the compiled rule stores only that unit and its bounds alongside
the original parameters. `bytes` reads the UTF-8 byte length. `chars`
uses the built-in scalar count. The optional `graphemes` feature adds
`unicode-segmentation`. Its iterator stops after the first cluster beyond
the upper limit, or at the lower limit when the byte length guarantees the
upper limit. No input or list of boundaries is cached.

`containsany` and `excludesall`
use direct search for one candidate or two short strings. Larger inputs
can reuse an ASCII bitset and a set of non-ASCII scalar values. Each index
belongs to the bound parameters. Neither optimization retains input text.

Compiled expressions and derive rules each have a per-thread table of weak
references. The first shared hit allocates 128 slots. If all eight probes
are occupied by live handles, the table doubles up to 1,024 slots. Growth
clears only local hints, which subsequent hits repopulate. Hits verify cache
identity, the full key and eviction state. Capacity zero bypasses lookup and
storage. Validators bind rules independently.

All readers share one rule and one LRU order. New entries join a FIFO queue
in timestamp order. Eviction compares the queue head with the minimum heap
timestamp. An untouched oldest entry can be removed directly. A stale
candidate moves to the heap with its latest timestamp before the next
comparison. Each live entry has one ordering record. Retained `Compiled`
handles remain usable after eviction.

Each entry can allocate up to 32 reader handles on demand to spread reference
count updates. Each validator allocates up to 16 groups of counters on demand.
Workers update one group per thread. The `stats()` snapshot sums all initialized
groups, including counts from workers that have exited.

With caching enabled, concurrent callers share the first successful schema
compilation. The mutex protects compiler registration and waiting. Signature
and parameter callbacks run outside the mutex. Reentering the same validator
on its compiling thread returns `Error::InvalidSchema`, even with caching disabled.
An error or panic during compilation releases waiters without publishing a
partial tree. A later call can retry.

Derive prepares each rule before execution. A direct `dive` reuses the
prepared rules across all items, so two rules on 1,024 strings make two
spec lookups. For each selected dynamic item, all direct rules at that level
undergo preflight with the concrete kind before any rule can short-circuit.
Map keys and values have separate preflights. Nested collections follow the
same process as their items are visited.

Each generated rule initializes its literal name and parameters
once. Binding and parameter checks still use the current validator and
instance. Validators with different configurations can validate the same type.

For integers, `oneof`, `noneof`, `oneofci` and `noneofci` parse candidates in
declaration order during preflight or when a dynamic numeric kind first
becomes known. Bound parameters cache signed and unsigned sets independently. Checks use binary search over
sorted, deduplicated values. Errors retain the original text, order and duplicates.

Exact string choices compare the first candidate directly. Lists of up to
32 entries use a linear scan. Larger lists scan on first use and sort the
remaining positions on reuse. Binary search then reads the original strings
without copying them. A prior numeric lookup can already have initialized
the list cache for a dynamic value.

`oneofci` and `noneofci` compare small ASCII lists directly. For more than
eight ASCII candidates, a first-item hit avoids indexing. The first lookup
past that item scans the list and the next builds a shared hash set. Unicode
comparisons cache whole-string lowercase mappings as needed. Bound parameters
and errors share the original values. Mutating a clone through `insert`,
`insert_list` or `insert_pairs` detaches its storage.

`lowercase` and `uppercase` scan nonempty ASCII inputs without copying.
`eq_ignore_case` and `ne_ignore_case` compare ASCII directly. Unicode
comparisons use whole-string lowercase mappings and cache only the fixed
parameter on the plan. Errors retain the original spelling.

`Config::scene` stores owned selector text and offsets. A named selection
uses the same execution path as `partial`. A configuration fork shares the
immutable paths, while each call owns its index and match flags. No request
data or field matches are shared between concurrent calls.

Each `partial` or `except` call builds a flat prefix tree over its selectors.
Nested validation carries the current node and the parent's selection state.
Only branching nodes need a hash lookup. The original selector order determines
which unknown field is reported first. For unvisited paths, the generated
lookup checks declarations and concrete collection entries without running
rules. Unvisited map selectors are sorted separately so one traversal can
resolve multiple suffixes under each key. After a fail-fast error, lookup
stays limited to selectors relevant to that error. Filters reuse a thread-local string while calling the predicate,
retaining at most 4 KiB per thread. The buffer is released before any await.

For `partial` on vectors, arrays and slices, a single selected index
addresses its element directly. Sparse multi-index requests lazily sort
index edges by parent and numeric position once per call. Each collection
visits its selected indices in ascending order. Selecting a parent or at
least half the positions keeps the sequential scan, as do `except` and
`filter`. The usual selection checks still run on each visited element.

Map selection uses direct lookup for a single string, integer, boolean or
character key in a standard `BTreeMap` or `HashMap`. For sparse multi-key
requests, `BTreeMap` visits unique hits in key order. When fewer than half
the keys are requested, `HashMap` looks up candidates and uses the original
iterator to recover their order. It compares borrowed key identities without
formatting paths for unrelated entries. Up to eight hits use the candidate
list directly. Larger sets use a temporary hash set. Dense requests and
generic or custom display keys retain the regular scan. Each candidate is
checked against the exact JSON-escaped path.

Derived nested collections await elements in order. Schema validation walks
the compiled fields in depth-first order. Each request reuses a path string
and reads input fields as traversal reaches them. Each depth caches up to four
distinct sibling references inline. Additional siblings use stable positions
in the sorted path and field lists. The row allocates pages of 32 slots on
demand, resolves only requested values and clears them before the next row.
Borrowed references remain valid across awaits.
A frame remembers the next sibling and array
index while child rules run. The traversal loop awaits each rule without
boxing a recursive future for each object.

### Schema collections

Each collection position binds its rules once. Item and map value nodes may
contain other collections or named fields. Entry rules have no implicit access
to enclosing siblings. Named fields in an object resolve targets in that object.

Array and map cursors live in reusable traversal frames. Each frame records
where to resume after a child finishes. Map keys use the same JSON escaping
as derive. A scope with `deny_unknown_fields` reports extra names after the
declared fields. Projection can discard the contents of unknown keys while
still validating their serialization. Fully retained parents keep their subtrees.

### Native IP addresses

With the network feature, `ip`, `ipv4` and `ipv6` use the family of a native
Rust address directly. `Option` forwards the address when present. Other
values keep the text parser, and a native address still exposes its string
representation to rules that need it.

### Schema identity

Parsing appends the typed content fingerprint into one buffer. Strings and
keys use byte lengths. Arrays retain item order. Objects use sorted keys,
even when the consumer enables `serde_json/preserve_order`. Only an object
whose keys are out of order needs a temporary list of entries.

### Serde input

`check_serde` walks the input once and builds a JSON value containing the
data needed by the compiled schema. Omitted fields still run their serializer.
Duplicate keys, depth, finite floats, number ranges and embedded raw JSON
are checked before any rule runs. A stored map key belongs to the output
object. Only omitted keys need separate duplicate tracking.

The compiler can retain a complete value, select named fields, apply a
plan per array element or keep an array count. An explicit `items` node
preserves each position and applies its own plan only when the parent
allows projection. Plain object items with no item-level rules use the
same row cursor as an array with `fields`. Item-specific rules still run
before descent. Strict scopes retain unknown names for diagnostics.

Only declared arrays without child fields or item declarations can use counts. The serializer
visits each item and ignores length hints for counting. The private count
representation preserves array type and emptiness. Validation reads it only
inside projected subtrees. A fully retained parent and every `check_map`
input use ordinary array lengths throughout their descendants.

Nested projection preserves array positions and the declared paths used by
keyed `unique`. Rules that inspect whole objects, such as `omitempty` or
object length checks, retain those objects. The compiler combines the data requirements of all
rules, including aliases and alternatives. Array presence, length conditions
and length comparisons across fields can share a count. A rule such as bare
`unique` retains the elements. The compiler binds count access for nested
paths after applying all full-subtree requirements. Direct validation and
sibling lookups share the same interpretation of a projected row.
Conditions use literal sibling names. Extensions can inspect any sibling, so
their scope retains all declared children in full. The built-in `regex` cache is local to the configuration
and does not disable projection of sibling objects or arrays.
The same asynchronous tree handles the result and `check_map` inputs.

### Collection checks

A projected rule such as `unique(id)` reads only its requested keys, one
object at a time. The keys borrow the input and retain declared numeric
types. Missing or null values compare as absent, while a malformed key
skips that object for this rule. Ordinary traversal reports type errors
at the original indices. Uniqueness checks grow their sets as distinct
keys arrive and stop at the first duplicate. With `fail_fast(true)`, a
failed rule can end validation before the remaining rows are loaded.

Field errors own their paths. Only mapped errors allocate separate external paths. Aliases retain the displayed rule separately from the failure code.
A rule group renders the Rust and external paths lazily. If a rule reads
them, the final failing step or a fail-fast exit can transfer the stored
paths to its error. Earlier failures copy an observed pair so later steps
can still borrow it. Each collection position has its own group execution.
Nested validation reuses the first error vector.

Numeric comparisons cache the parsed bounds by representation and keep
the original text for error reports. Field namespaces are rendered on demand.

Ordinary aliases expand at compile time and share bound actions. An alias
inside an alternative tracks a local failure flag. Only the outer expression
creates a field error when every branch fails. Nested alternatives use
`Box::pin` for recursive futures. With fail-fast disabled, later checks still
run in order and execution errors propagate immediately. Groups of built-ins
whose parameter checks depend only on declared kind and bound arguments
remember the first successfully checked kind. Other kinds, dynamic values
and extensions follow their existing preflight paths.

Alias expansion allows 32 levels and 4,096 checks per compiled group.
Alias references, repeated uses and alternative branches count toward this
limit. Shared subgroups preserve execution order and error multiplicity.
Exceeding either limit returns `Error::InvalidRuleExpression`.

New extension points belong in their domain module. The derive macro only emits
field access and execution calls; rule implementations, signatures, errors, and
Schema execution remain in the shared core.

These are intentional limits in the current API surface:

- Parameterized `unique` supports single, compound, and nested element paths in
  Vec, arrays, slice references, and Schema object arrays; it does not support
  maps, native direct values, or use inside `dive(...)`.
- Nested field targets are relative and downward-only. Parent/root paths,
  collection indices, map keys, and conditional-rule paths are not supported.
- Derive code must spell element paths explicitly because a runtime alias cannot
  generate Rust field access. Schema aliases can contain parameterized unique
  expressions because Schema fields are available at runtime.
- Derived presence and size checks prefer an existing `Value` implementation.
  For children deriving only `Validate`, the macro uses presence for `nested`
  and length for containers with `dive(...)`. Rules that inspect elements
  directly, such as bare `unique`, still need `Value`.
- A compiled plan records the target names declared by field signatures,
  including aliases and alternatives. The validator checks their current
  input values before reusing parameter checks or taking a shortcut.
- Native time validation is limited to `std::time::SystemTime`; `Duration`,
  `chrono`, and `time` crate values are not built in.
- `country_code` and related country aliases are not built in yet.
- Framework integrations are not bundled; applications or adapters choose the
  locale and response format.
- Rust runtime reflection is not required from users. Field access is generated
  by `#[derive(Validate)]` and kept behind the public validation DSL.

## Request state and caches

Validator handles share configuration, schema, caches and statistics through an `Arc`. Binding data creates a new handle. Registering another rule or alias while handles coexist forks the registry and builds fresh expression, group, spec and schema caches. Prefer registering rules during startup.

Each execution borrows the request data. Nested checks and collection entries propagate the borrow without cloning an `Arc` per element. The standard library's `Any` only checks the application data type during lookup. Input and rule dispatch continue to use `Value`, `Kind` and `Rule`.

Preflight cannot see request data, so cache hits and misses have consistent semantics. Shared groups, schema trees and metrics never retain the bound data. An explicitly bound compiled handle and its clones retain the context for their own lifetimes.

## Collection paths

Each generated collection loop owns a reusable path buffer. Map keys are
JSON-escaped. Checks borrow the current path across await points, and
errors own their final names. Schema arrays reuse a path prefix while
iterating. Buffers are local to each traversal, so concurrent calls share
no mutable path state.
