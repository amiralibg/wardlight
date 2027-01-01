//! Which saved logins belong to the page in front.
//!
//! Sites are compared by *registrable domain*, the part someone had to buy:
//! `gist.github.com` is GitHub, `github.com.example.net` isn't, and two
//! people's pages on `github.io` are two sites. What counts as buyable is the
//! public suffix list's to say, not a count of dots.
//!
//! Pages over plain http get nothing, except on this computer and the local
//! network, where routers and dev servers live.

use std::net::{Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

/// How well a saved login fits a page, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// Saved for this very host (`www.` aside).
    Host,
    /// Saved for another host of the same site.
    Site,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// `None` when saved without a scheme.
    https: Option<bool>,
    host: Host<String>,
    /// The port as written; `None` is the scheme's own.
    port: Option<u16>,
}

impl Place {
    fn of(u: &Url) -> Option<Self> {
        let https = match u.scheme() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        Some(Self { https: Some(https), host: u.host()?.to_owned(), port: u.port() })
    }

    /// A page's address, as the browser gives it.
    fn page(url: &str) -> Option<Self> {
        Self::of(&Url::parse(url).ok()?)
    }

    /// An address from the vault, where `example.com` will do.
    fn saved(url: &str) -> Option<Self> {
        let url = url.trim();
        if url.is_empty() {
            return None;
        }
        if url.contains("://") {
            return Self::page(url);
        }
        let mut p = Self::page(&format!("https://{url}"))?;
        p.https = None;
        Some(p)
    }

    /// `www.` says nothing about whose site it is.
    fn name(&self) -> Option<&str> {
        match &self.host {
            Host::Domain(d) => Some(d.strip_prefix("www.").unwrap_or(d)),
            _ => None,
        }
    }

    /// The domain someone registered, in lower case and punycode.
    fn registrable(&self) -> Option<&str> {
        match &self.host {
            Host::Domain(d) if d.contains('.') => psl::domain_str(d),
            _ => None,
        }
    }

    /// Hosts with no owner the public suffix list could know: addresses,
    /// `localhost`, `nas`. Another port there is another service.
    fn is_bare(&self) -> bool {
        match &self.host {
            Host::Domain(d) => !d.contains('.') || d.ends_with(".localhost"),
            _ => true,
        }
    }

    /// On this computer or the local network.
    fn is_near(&self) -> bool {
        match &self.host {
            Host::Ipv4(a) => near4(*a),
            Host::Ipv6(a) => near6(*a),
            Host::Domain(d) => !d.contains('.') || [".localhost", ".local", ".lan", ".internal", ".home.arpa"].iter().any(|s| d.ends_with(s)),
        }
    }

    fn port_over(&self, https: bool) -> u16 {
        self.port.unwrap_or(if https { 443 } else { 80 })
    }

    fn same_site(&self, o: &Self) -> bool {
        self.https == o.https && (self.host == o.host || self.registrable().is_some_and(|d| o.registrable() == Some(d)))
    }
}

fn near4(a: Ipv4Addr) -> bool {
    a.is_loopback() || a.is_private() || a.is_link_local()
}

fn near6(a: Ipv6Addr) -> bool {
    a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local() || a.to_ipv4_mapped().is_some_and(near4)
}

/// A page Wardlight may fill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    at: Place,
    https: bool,
}

impl Page {
    /// `url` is the frame with the sign-in fields and `top` the page in the
    /// address bar, both as the browser reports them. `None` when nothing may
    /// be filled there: plain http out on the internet, files and browser
    /// pages, or a frame from another site than the one the person sees.
    pub fn new(url: &str, top: &str) -> Option<Self> {
        let (at, top) = (Place::page(url)?, Place::page(top)?);
        let ok = |p: &Place| p.https == Some(true) || p.is_near();
        if !ok(&at) || !ok(&top) || !at.same_site(&top) {
            return None;
        }
        let https = at.https == Some(true);
        Some(Self { at, https })
    }

    /// What to call it: `github.com`, `192.168.1.1:8080`.
    pub fn name(&self) -> String {
        let host = self.at.name().map_or_else(|| self.at.host.to_string(), str::to_owned);
        match self.at.port {
            Some(p) => format!("{host}:{p}"),
            None => host,
        }
    }

    /// `https://accounts.example.com:8443`, to check the page hasn't moved.
    pub fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        match self.at.port {
            Some(p) => format!("{scheme}://{}:{p}", self.at.host),
            None => format!("{scheme}://{}", self.at.host),
        }
    }

    /// The site, for remembering what was just filled there.
    pub fn site(&self) -> String {
        self.at.registrable().map_or_else(|| self.name(), str::to_owned)
    }

    /// Does a login saved for `url` belong here?
    pub fn fits(&self, url: &str) -> Option<Fit> {
        let saved = Place::saved(url)?;
        // Saved for https: never over http. The other way round is an upgrade.
        if !self.https && saved.https == Some(true) {
            return None;
        }
        if self.at.is_bare() || saved.is_bare() {
            let same = self.at.host == saved.host && self.at.port_over(self.https) == saved.port_over(saved.https.unwrap_or(self.https));
            return same.then_some(Fit::Host);
        }
        if self.at.name() == saved.name() && saved.port.is_none_or(|p| p == self.at.port_over(self.https)) {
            return Some(Fit::Host);
        }
        let d = self.at.registrable()?;
        (saved.registrable() == Some(d)).then_some(Fit::Site)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(page: &str, saved: &str) -> Option<Fit> {
        Page::new(page, page)?.fits(saved)
    }

    #[test]
    fn the_same_site() {
        for (page, saved, want) in [
            ("https://github.com/login", "https://github.com/login", Fit::Host),
            ("https://github.com/login", "github.com", Fit::Host),
            ("https://www.figma.com/", "https://figma.com", Fit::Host),
            ("https://figma.com/", "www.figma.com", Fit::Host),
            ("https://gist.github.com/", "https://github.com", Fit::Site),
            ("https://account.proton.me/login", "https://mail.proton.me", Fit::Site),
            ("https://login.bbc.co.uk/", "https://www.bbc.co.uk", Fit::Site),
            ("https://GitHub.com/", "HTTPS://GITHUB.COM", Fit::Host),
            // Saved before the site moved to https.
            ("https://example.com/", "http://example.com/", Fit::Host),
            ("https://example.com:8443/", "https://example.com:8443", Fit::Host),
            ("https://example.com:8443/", "example.com", Fit::Host),
            ("https://example.com/", "https://example.com:8443", Fit::Site),
            // The same name with the root's dot.
            ("https://github.com./", "https://github.com", Fit::Site),
            // As it's written, and as the browser sends it.
            ("https://xn--bcher-kva.example/", "https://bücher.example", Fit::Host),
        ] {
            assert_eq!(fit(page, saved), Some(want), "{page} {saved}");
        }
    }

    #[test]
    fn lookalikes_and_neighbours() {
        for (page, saved) in [
            ("https://github.com.example.net/", "https://github.com"),
            ("https://notgithub.com/", "https://github.com"),
            ("https://github.co/", "https://github.com"),
            // `і` is Cyrillic.
            ("https://gіthub.com/", "https://github.com"),
            // The name before the @ is a user name, not the site.
            ("https://github.com@evil.example/", "https://github.com"),
            // Shared hosts: each name is its own owner.
            ("https://mallory.github.io/", "https://sam.github.io"),
            ("https://mallory.github.io/", "https://github.io"),
            ("https://b.vercel.app/", "https://a.vercel.app"),
            ("https://two.co.uk/", "https://one.co.uk"),
            ("https://example.com/", "https://example.org"),
            ("https://example.com/", ""),
            ("https://example.com/", "not a url at all"),
        ] {
            assert_eq!(fit(page, saved), None, "{page} {saved}");
        }
        // Your own page there still matches.
        assert_eq!(fit("https://sam.github.io/app", "https://sam.github.io"), Some(Fit::Host));
    }

    #[test]
    fn plain_http_only_nearby() {
        assert!(Page::new("http://example.com/login", "http://example.com/login").is_none());
        assert_eq!(fit("http://192.168.1.1/", "http://192.168.1.1"), Some(Fit::Host));
        assert_eq!(fit("http://192.168.1.1/", "192.168.1.1"), Some(Fit::Host));
        assert_eq!(fit("http://nas.local/", "nas.local"), Some(Fit::Host));
        assert_eq!(fit("http://localhost:3000/", "localhost:3000"), Some(Fit::Host));
        // Saved for https, asked for over http.
        assert_eq!(fit("http://192.168.1.1/", "https://192.168.1.1"), None);
        assert_eq!(fit("http://8.8.8.8/", "http://8.8.8.8"), None);
    }

    #[test]
    fn another_port_on_a_bare_host_is_another_service() {
        assert_eq!(fit("http://localhost:3000/", "localhost:4000"), None);
        assert_eq!(fit("http://localhost:3000/", "localhost"), None);
        assert_eq!(fit("https://192.168.1.20:5001/", "https://192.168.1.20:5001"), Some(Fit::Host));
        assert_eq!(fit("https://192.168.1.20:5001/", "https://192.168.1.20"), None);
        assert_eq!(fit("https://192.168.1.21/", "https://192.168.1.20"), None);
        assert_eq!(fit("http://[::1]:8080/", "http://[::1]:8080"), Some(Fit::Host));
    }

    #[test]
    fn frames() {
        let page = |url: &str, top: &str| Page::new(url, top);
        // The bank's sign-in form in a frame on a page that isn't the bank's.
        assert!(page("https://bank.example/login", "https://evil.test/").is_none());
        assert!(page("https://mallory.github.io/", "https://sam.github.io/").is_none());
        assert!(page("http://localhost/", "https://example.com/").is_none());
        // Apple's own sign-in frame on Apple's page.
        assert_eq!(page("https://idmsa.apple.com/auth", "https://account.apple.com/").unwrap().name(), "idmsa.apple.com");
    }

    #[test]
    fn nothing_for_pages_that_are_not_sites() {
        for u in ["file:///tmp/login.html", "about:blank", "data:text/html,hi", "chrome-extension://abc/page.html", "chrome://settings", "javascript:1", "", "https://"] {
            assert!(Page::new(u, u).is_none(), "{u}");
        }
    }

    #[test]
    fn names_and_origins() {
        let p = Page::new("https://www.linear.app/login?next=/x", "https://www.linear.app/").unwrap();
        assert_eq!((p.name().as_str(), p.origin().as_str(), p.site().as_str()), ("linear.app", "https://www.linear.app", "linear.app"));
        let p = Page::new("http://192.168.1.1:8080/", "http://192.168.1.1:8080/").unwrap();
        assert_eq!((p.name().as_str(), p.origin().as_str(), p.site().as_str()), ("192.168.1.1:8080", "http://192.168.1.1:8080", "192.168.1.1:8080"));
    }
}
