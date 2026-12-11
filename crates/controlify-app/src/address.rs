//! Manual "connect to address" input parsing. The host is not resolved here.

use std::net::Ipv6Addr;

use controlify_net::listener::DEFAULT_PORT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    Empty,
    BadHost,
    BadPort,
}

/// Accepts `host`, `host:port`, IPv4, `[v6]`, `[v6]:port` and bare IPv6.
pub fn parse_address(input: &str) -> Result<(String, u16), AddressError> {
    let s = input.trim();
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').ok_or(AddressError::BadHost)?;
        match tail {
            "" => (host, None),
            _ => (
                host,
                Some(tail.strip_prefix(':').ok_or(AddressError::BadHost)?),
            ),
        }
    } else if s.matches(':').count() > 1 {
        if s.parse::<Ipv6Addr>().is_err() {
            return Err(AddressError::BadHost);
        }
        (s, None)
    } else {
        match s.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (s, None),
        }
    };
    if host.is_empty() {
        return Err(AddressError::Empty);
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AddressError::BadHost);
    }
    let port = match port {
        None => DEFAULT_PORT,
        Some(p) => match p.parse::<u16>() {
            Ok(n) if n != 0 => n,
            _ => return Err(AddressError::BadPort),
        },
    };
    Ok((host.to_owned(), port))
}
