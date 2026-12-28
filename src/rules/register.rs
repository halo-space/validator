#[cfg(feature = "format")]
use super::format;
#[cfg(feature = "network")]
use super::network;
use super::{choice, collection, compare, field, required, size, string};
use crate::core::{Error, Outcome, Registry};
use choice::{NoneOf, NoneOfCi, OneOf, OneOfCi};
use collection::Unique;
use compare::{Eq, EqIgnoreCase, Gt, Gte, Lt, Lte, Ne, NeIgnoreCase};
#[cfg(feature = "format")]
use format::{
    Base32, Base64, Base64RawUrl, Base64Url, Bic, BicIso93622014, Cmyk, CreditCard, Cron, Cve,
    DataUri, DateTime, DnsRfc1035Label, Duration, E164, Ein, Email, EthAddr, HexColor, Hexadecimal,
    Hsl, Hsla, Html, HtmlEncoded, Isbn, Isbn10, Isbn13, Issn, Json, Jwt, Latitude, Longitude,
    LuhnChecksum, Mac, Md4, Md5, Mongodb, MongodbConnectionString, Origin, Regex, Rgb, Rgba,
    Ripemd128, Ripemd160, Semver, Sha256, Sha384, Sha512, Ssn, Tiger128, Tiger160, Tiger192,
    UrlEncoded,
};
#[cfg(feature = "network")]
use network::{
    Cidr, Cidrv4, Cidrv6, Fqdn, Hostname, HostnamePort, HostnameRfc1123, Http, Https, Ip, Ipv4,
    Ipv6, Port, Tcp, Tcp4, Tcp6, Udp, Udp4, Udp6, Ulid, Uri, Url, Uuid, Uuid3, Uuid3Rfc4122, Uuid4,
    Uuid4Rfc4122, Uuid5, Uuid5Rfc4122, Uuid7, UuidRfc4122,
};
use required::{IsDefault, Required};
use size::{Length, Max, Min, Range};
use string::{
    Alpha, AlphaSpace, AlphaUnicode, Alphanum, AlphanumSpace, AlphanumUnicode, Ascii, Boolean,
    Contains, ContainsAny, ContainsRune, EndsNotWith, EndsWith, Excludes, ExcludesAll,
    ExcludesRune, Lowercase, Multibyte, Number, Numeric, PrintAscii, StartsNotWith, StartsWith,
    Uppercase,
};

// Keep registration and direct dispatch in the same feature-gated table.
// Only user extensions require a type-erased future.
macro_rules! handlers {
    ($($gate:meta => { $($tag:literal => $name:ident,)+ })+) => {
        #[derive(Clone)]
        pub(crate) enum Handler {
            $($(#[cfg($gate)] $name,)+)+
            #[cfg(feature = "format")]
            Regex(Regex),
            Length(Length),
            Relation(field::Compare),
            Condition(field::Check),
            Erased(std::sync::Arc<dyn crate::core::Runner>),
        }

        pub(crate) fn load(registry: &mut Registry) -> Result<(), Error> {
            $(
                #[cfg($gate)]
                { $(registry.handler($tag.into(), Handler::$name)?;)+ }
            )+
            registry.handler("length".into(), Handler::Length(Length::default()))?;
            field::load(registry)
        }

        impl Handler {
            pub(crate) fn bind(&self, params: &crate::Params) -> Result<Self, Error> {
                Ok(match self {
                    Self::Length(_) => Self::Length(Length::bind(params)?),
                    #[cfg(feature = "format")]
                    Self::Regex(rule) => Self::Regex(rule.bind(params)),
                    _ => self.clone(),
                })
            }

            pub(crate) fn metadata(&self) -> &dyn crate::core::Metadata {
                match self {
                    $($(#[cfg($gate)] Self::$name => &$name,)+)+
                    #[cfg(feature = "format")]
                    Self::Regex(rule) => rule,
                    Self::Length(rule) => rule,
                    Self::Relation(rule) => rule,
                    Self::Condition(rule) => rule,
                    Self::Erased(rule) => rule.as_ref(),
                }
            }

            pub(crate) async fn check(&self, field: &crate::Field<'_>) -> Result<Outcome, Error> {
                let result = match self {
                    $($(#[cfg($gate)] Self::$name => crate::Rule::check(&$name, field).await,)+)+
                    #[cfg(feature = "format")]
                    Self::Regex(rule) => crate::Rule::check(rule, field).await,
                    Self::Length(rule) => crate::Rule::check(rule, field).await,
                    Self::Relation(rule) => crate::Rule::check(rule, field).await,
                    Self::Condition(rule) => return rule.check(field).await,
                    Self::Erased(rule) => return rule.check(field).await,
                };
                result.map(Outcome::from)
            }
        }
    };
}

// How much of a declared array a rule can observe, including its targets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    Length,
    Value,
    Scope,
}

impl Handler {
    pub(crate) fn read(&self) -> Read {
        match self {
            Self::Required
            | Self::IsDefault
            | Self::Length(_)
            | Self::Min
            | Self::Max
            | Self::Range
            | Self::Eq
            | Self::Ne
            | Self::Gt
            | Self::Gte
            | Self::Lt
            | Self::Lte
            | Self::Condition(_)
            | Self::Relation(_) => Read::Length,
            Self::Erased(_) => Read::Scope,
            _ => Read::Value,
        }
    }

    pub(crate) fn schema_signature(&self) -> crate::Signature {
        // Only native SystemTime can compare against the captured clock.
        // Even an untyped JSON field must supply an explicit bound.
        match self {
            Self::Gt | Self::Gte | Self::Lt | Self::Lte => crate::Signature::text("value"),
            _ => self.metadata().signature(),
        }
    }
}

handlers! {
    all() => {
        "required" => Required,
        "isdefault" => IsDefault,
        "min" => Min,
        "max" => Max,
        "eq" => Eq,
        "ne" => Ne,
        "gt" => Gt,
        "gte" => Gte,
        "lt" => Lt,
        "lte" => Lte,
        "range" => Range,
        "oneof" => OneOf,
        "noneof" => NoneOf,
        "oneofci" => OneOfCi,
        "noneofci" => NoneOfCi,
        "containsany" => ContainsAny,
        "excludesall" => ExcludesAll,
        "eq_ignore_case" => EqIgnoreCase,
        "ne_ignore_case" => NeIgnoreCase,
        "unique" => Unique,
        "contains" => Contains,
        "containsrune" => ContainsRune,
        "excludes" => Excludes,
        "excludesrune" => ExcludesRune,
        "startswith" => StartsWith,
        "endswith" => EndsWith,
        "startsnotwith" => StartsNotWith,
        "endsnotwith" => EndsNotWith,
        "ascii" => Ascii,
        "printascii" => PrintAscii,
        "multibyte" => Multibyte,
        "alpha" => Alpha,
        "alphaspace" => AlphaSpace,
        "alphaunicode" => AlphaUnicode,
        "alphanum" => Alphanum,
        "alphanumspace" => AlphanumSpace,
        "alphanumunicode" => AlphanumUnicode,
        "numeric" => Numeric,
        "number" => Number,
        "lowercase" => Lowercase,
        "uppercase" => Uppercase,
        "boolean" => Boolean,
    }
    feature = "format" => {
        "email" => Email,
        "json" => Json,
        "datetime" => DateTime,
        "e164" => E164,
        "base32" => Base32,
        "base64" => Base64,
        "base64url" => Base64Url,
        "base64rawurl" => Base64RawUrl,
        "hexadecimal" => Hexadecimal,
        "url_encoded" => UrlEncoded,
        "html" => Html,
        "html_encoded" => HtmlEncoded,
        "jwt" => Jwt,
        "mac" => Mac,
        "semver" => Semver,
        "origin" => Origin,
        "datauri" => DataUri,
        "latitude" => Latitude,
        "longitude" => Longitude,
        "ssn" => Ssn,
        "md4" => Md4,
        "md5" => Md5,
        "sha256" => Sha256,
        "sha384" => Sha384,
        "sha512" => Sha512,
        "ripemd128" => Ripemd128,
        "ripemd160" => Ripemd160,
        "tiger128" => Tiger128,
        "tiger160" => Tiger160,
        "tiger192" => Tiger192,
        "eth_addr" => EthAddr,
        "mongodb" => Mongodb,
        "mongodb_connection_string" => MongodbConnectionString,
        "dns_rfc1035_label" => DnsRfc1035Label,
        "cve" => Cve,
        "cron" => Cron,
        "duration" => Duration,
        "ein" => Ein,
        "bic_iso_9362_2014" => BicIso93622014,
        "bic" => Bic,
        "isbn" => Isbn,
        "isbn10" => Isbn10,
        "isbn13" => Isbn13,
        "issn" => Issn,
        "credit_card" => CreditCard,
        "luhn_checksum" => LuhnChecksum,
        "hexcolor" => HexColor,
        "rgb" => Rgb,
        "rgba" => Rgba,
        "hsl" => Hsl,
        "hsla" => Hsla,
        "cmyk" => Cmyk,
    }
    feature = "network" => {
        "url" => Url,
        "uri" => Uri,
        "http" => Http,
        "https" => Https,
        "ip" => Ip,
        "ipv4" => Ipv4,
        "ipv6" => Ipv6,
        "cidr" => Cidr,
        "cidrv4" => Cidrv4,
        "cidrv6" => Cidrv6,
        "hostname" => Hostname,
        "hostname_port" => HostnamePort,
        "hostname_rfc1123" => HostnameRfc1123,
        "fqdn" => Fqdn,
        "port" => Port,
        "uuid" => Uuid,
        "uuid3" => Uuid3,
        "uuid4" => Uuid4,
        "uuid5" => Uuid5,
        "uuid7" => Uuid7,
        "uuid_rfc4122" => UuidRfc4122,
        "uuid3_rfc4122" => Uuid3Rfc4122,
        "uuid4_rfc4122" => Uuid4Rfc4122,
        "uuid5_rfc4122" => Uuid5Rfc4122,
        "ulid" => Ulid,
        "tcp4" => Tcp4,
        "tcp6" => Tcp6,
        "tcp" => Tcp,
        "udp4" => Udp4,
        "udp6" => Udp6,
        "udp" => Udp,
    }
}

#[cfg(feature = "format")]
impl Handler {
    pub(crate) fn regex(capacity: usize) -> Self {
        Self::Regex(Regex::new(capacity))
    }
}

// Rules with mutable caches belong to one configuration.
pub(crate) fn load_local(_registry: &mut Registry) -> Result<(), Error> {
    #[cfg(feature = "format")]
    _registry.handler("regex".into(), Handler::regex(crate::core::CAPACITY))?;
    Ok(())
}
