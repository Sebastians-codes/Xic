//! An address taken apart, so that one sees where it leads. Pure.

use crate::item::{decoded, shown};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// Who is asked, with the port if one is named, and never with what stands before an `@`.
    pub host: String,
    pub path: Vec<String>,
    /// What is asked for, by its names.
    pub asks: Vec<(String, String)>,
    /// The place on the page.
    pub part: String,
}

impl Link {
    pub fn of(text: &str) -> Self {
        let text = text.trim();
        let (scheme, rest) = text.split_once(':').unwrap_or(("", text));
        let (rest, part) = rest.split_once('#').unwrap_or((rest, ""));
        let (rest, asks) = rest.split_once('?').unwrap_or((rest, ""));
        let rest = rest.trim_start_matches('/');
        let (host, path) = match scheme {
            // the name before the @ is who it is for
            "mailto" => (rest, ""),
            _ => {
                let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
                (host.rsplit('@').next().unwrap_or(host), path)
            }
        };
        let asks = asks.split('&').filter(|ask| !ask.is_empty()).map(|ask| {
            let (name, is) = ask.split_once('=').unwrap_or((ask, ""));
            (said(name), said(&is.replace('+', " ")))
        });
        Self {
            host: said(host),
            path: path.split('/').filter(|step| !step.is_empty()).map(said).collect(),
            asks: asks.collect(),
            part: said(part),
        }
    }

    /// What is behind the host, in a line.
    pub fn rest(&self) -> String {
        let mut rest: String = self.path.iter().map(|step| format!("/{step}")).collect();
        if !self.asks.is_empty() {
            rest.push_str(" ?");
        }
        if !self.part.is_empty() {
            rest.extend([" #", &self.part]);
        }
        rest.trim_start().to_owned()
    }
}

fn said(text: &str) -> String {
    decoded(text).chars().map(shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_says_where_it_leads_and_what_it_asks() {
        let link = Link::of("https://xic.example:8080/a%20b//c?q=snow+man&on&n=%E2%82%AC#Top");
        assert_eq!((&*link.host, &*link.part), ("xic.example:8080", "Top"));
        assert_eq!(link.path, ["a b", "c"]);
        let asks: Vec<_> = link.asks.iter().map(|(name, is)| (&**name, &**is)).collect();
        assert_eq!(asks, [("q", "snow man"), ("on", ""), ("n", "€")]);
        assert_eq!(link.rest(), "/a b/c ? #Top");
        assert_eq!(Link::of("https://xic.example/").rest(), "");
    }

    #[test]
    fn who_is_asked_is_not_who_is_named_before_it() {
        assert_eq!(Link::of("https://bank.example@other.example/login").host, "other.example");
        assert_eq!(Link::of("mailto:mara@xic.example?subject=Hi").host, "mara@xic.example");
        assert_eq!(Link::of("https://a.example?x=/b@c").host, "a.example");
    }
}
