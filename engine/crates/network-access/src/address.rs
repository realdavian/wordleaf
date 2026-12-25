use std::fmt;
use std::net::IpAddr;

use reqwest::Url;

/// Where a service answers, as its documentation gives it, such as `https://api.deepseek.com` or
/// `http://localhost:11434/v1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceAddress(Url);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressProblem {
    #[error(
        "This is not the address of a service. It begins with https://, such as https://api.example.com/v1."
    )]
    NotAnAddress,
    #[error(
        "This address is not secure: what is sent to it can be read on the way. Use one that begins with https://."
    )]
    NotSecure,
}

impl ServiceAddress {
    /// The end that all such services share may be there or not.
    pub fn new(address: &str) -> Result<Self, AddressProblem> {
        let address = address.trim().trim_end_matches('/');
        let address = address.strip_suffix("/chat/completions").unwrap_or(address);
        let mut url = Url::parse(address).map_err(|_| AddressProblem::NotAnAddress)?;
        let is_plain = url.username().is_empty() && url.password().is_none();
        if !matches!(url.scheme(), "http" | "https") || !url.has_host() || !is_plain {
            return Err(AddressProblem::NotAnAddress);
        }
        url.set_query(None);
        url.set_fragment(None);
        let address = Self(url);
        if address.0.scheme() == "http" && !address.is_near() {
            return Err(AddressProblem::NotSecure);
        }
        Ok(address)
    }

    /// The computer it names, to show to the user.
    pub fn host(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }

    /// The computer and, where it is not the usual one, the port: two programs on one computer are two services.
    pub fn place(&self) -> String {
        match self.0.port() {
            Some(port) => format!("{}:{port}", self.host()),
            None => self.host().to_owned(),
        }
    }

    /// Whether what is sent there stays on this computer.
    pub fn is_on_this_computer(&self) -> bool {
        is_on_this_computer(&self.0)
    }

    /// Whether it is this computer or one in the same house, where services have no certificate.
    fn is_near(&self) -> bool {
        self.is_on_this_computer()
            || self.host().ends_with(".local")
            || match self.ip() {
                Some(IpAddr::V4(ip)) => ip.is_private() || ip.is_link_local(),
                Some(IpAddr::V6(ip)) => ip.is_unique_local() || ip.is_unicast_link_local(),
                None => false,
            }
    }

    fn ip(&self) -> Option<IpAddr> {
        ip_of(self.host())
    }

    /// `path` may end with a question, such as `models?limit=1000`.
    pub(crate) fn with(&self, path: &str) -> Url {
        let (path, question) = match path.split_once('?') {
            Some((path, question)) => (path, Some(question)),
            None => (path, None),
        };
        let mut url = self.0.clone();
        let base = url.path().trim_end_matches('/').to_string();
        url.set_path(&format!("{base}/{path}"));
        url.set_query(question);
        url
    }
}

pub(crate) fn is_on_this_computer(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    match ip_of(host) {
        Some(ip) => ip.is_loopback(),
        None => host == "localhost" || host.ends_with(".localhost"),
    }
}

fn ip_of(host: &str) -> Option<IpAddr> {
    host.trim_matches(['[', ']']).parse().ok()
}

impl fmt::Display for ServiceAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str().trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn an_address_is_taken_as_services_and_people_write_it() {
        for (written, sent_to) in [
            (
                "https://api.deepseek.com",
                "https://api.deepseek.com/chat/completions",
            ),
            (
                " https://a.example/v1/ ",
                "https://a.example/v1/chat/completions",
            ),
            (
                "https://a.example/v1/chat/completions",
                "https://a.example/v1/chat/completions",
            ),
            (
                "http://localhost:11434/v1",
                "http://localhost:11434/v1/chat/completions",
            ),
        ] {
            let address = ServiceAddress::new(written).unwrap();
            assert_eq!(address.with("chat/completions").as_str(), sent_to);
        }
        let address = ServiceAddress::new("https://a.example/v1").unwrap();
        assert_eq!(
            address.with("models?limit=9").as_str(),
            "https://a.example/v1/models?limit=9"
        );
        for wrong in [
            "",
            "api.deepseek.com",
            "file:///etc/hosts",
            "https://",
            "https://me:secret@a.example",
        ] {
            assert_eq!(
                ServiceAddress::new(wrong),
                Err(AddressProblem::NotAnAddress),
                "{wrong}"
            );
        }
    }

    #[test]
    fn two_programs_on_one_computer_are_two_places() {
        for (address, place) in [
            ("https://api.deepseek.com", "api.deepseek.com"),
            ("https://api.deepseek.com:443/v1", "api.deepseek.com"),
            ("http://localhost:11434/v1", "localhost:11434"),
            ("http://localhost:1234/v1", "localhost:1234"),
        ] {
            assert_eq!(ServiceAddress::new(address).unwrap().place(), place);
        }
    }

    #[test]
    fn only_a_computer_nearby_may_be_spoken_to_in_the_open() {
        for (address, stays_here) in [
            ("http://localhost:1234", true),
            ("http://127.0.0.1:1234", true),
            ("http://[::1]:1234", true),
            ("http://192.168.1.5:1234", false),
            ("http://studio.local:1234", false),
        ] {
            let address = ServiceAddress::new(address).unwrap();
            assert_eq!(address.is_on_this_computer(), stays_here, "{address}");
        }
        for address in [
            "http://api.example.com",
            "http://8.8.8.8",
            "http://localhost.example.com",
        ] {
            assert_eq!(
                ServiceAddress::new(address),
                Err(AddressProblem::NotSecure),
                "{address}"
            );
        }
    }
}
