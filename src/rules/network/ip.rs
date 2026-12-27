use std::net::{IpAddr as StdIpAddr, Ipv4Addr, Ipv6Addr};

use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Ip;

impl Rule for Ip {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        let value = field.value();
        if value.__ip().is_some() {
            return Ok(true);
        }
        Ok(value
            .string()
            .is_some_and(|text| text.parse::<StdIpAddr>().is_ok()))
    }
}

#[derive(Debug)]
pub(crate) struct Ipv4;

impl Rule for Ipv4 {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        let value = field.value();
        if let Some(ip) = value.__ip() {
            return Ok(ip.is_ipv4());
        }
        Ok(value
            .string()
            .is_some_and(|text| text.parse::<Ipv4Addr>().is_ok()))
    }
}

#[derive(Debug)]
pub(crate) struct Ipv6;

impl Rule for Ipv6 {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        let value = field.value();
        if let Some(ip) = value.__ip() {
            return Ok(ip.is_ipv6());
        }
        Ok(value
            .string()
            .is_some_and(|text| text.parse::<Ipv6Addr>().is_ok()))
    }
}
