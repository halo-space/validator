include!("rules/size_compare.rs");
#[cfg(feature = "format")]
include!("rules/format.rs");
#[cfg(feature = "network")]
include!("rules/network.rs");
include!("rules/unique.rs");
#[cfg(feature = "format")]
include!("rules/extended_format.rs");
#[cfg(feature = "format")]
include!("rules/boundaries.rs");
#[cfg(feature = "format")]
include!("rules/omitempty.rs");
#[cfg(feature = "format")]
include!("rules/color.rs");
include!("rules/choice.rs");
include!("rules/string.rs");
include!("rules/compare.rs");
#[cfg(feature = "network")]
include!("rules/network_common.rs");
