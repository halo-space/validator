mod cidr;
mod host;
mod hostname_port;
mod hostname_rfc1123;
mod http;
mod ip;
mod port;
mod socket;
mod ulid;
mod uri;
mod url;
mod uuid;

pub(super) use cidr::{Cidr, Cidrv4, Cidrv6};
pub(super) use host::{Fqdn, Hostname};
pub(super) use hostname_port::HostnamePort;
pub(super) use hostname_rfc1123::HostnameRfc1123;
pub(super) use http::{Http, Https};
pub(super) use ip::{Ip, Ipv4, Ipv6};
pub(super) use port::Port;
pub(super) use socket::{Tcp, Tcp4, Tcp6, Udp, Udp4, Udp6};
pub(super) use ulid::Ulid;
pub(super) use uri::Uri;
pub(super) use url::Url;
pub(super) use uuid::{
    Uuid, Uuid3, Uuid3Rfc4122, Uuid4, Uuid4Rfc4122, Uuid5, Uuid5Rfc4122, Uuid7, UuidRfc4122,
};

// Inspect raw text before parsing can normalize characters or discard a fragment.
fn invalid_text(value: &str) -> bool {
    value.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control())
}
