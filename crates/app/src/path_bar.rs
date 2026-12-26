//! The folders that lead to the one that is shown, each a button of the toolkit's path bar.

use logic::Place;
use paranoid_ui::Taking;

use crate::dragging::{TAKEN, verdict};
use crate::message::{Message, PathDid};

/// The bar.
pub type PathBar = paranoid_ui::PathBar<Place, Message>;

/// An empty one, which says what the user does with it.
pub(crate) fn path_bar() -> PathBar {
    PathBar::new()
        .on_choose(|place: &Place| Message::Path(PathDid::Go(place.clone())))
        .on_menu(|place, by| Message::Path(PathDid::Menu(place.clone(), by)))
        .takes(
            |_, over| verdict(over),
            |into, _| {
                let into = into.clone();
                Taking::read(&TAKEN, move |got| Message::Dropped(into, got))
            },
        )
}

/// The folders down to `deep`: from `home`, the home folder of its machine, if it is in there, else
/// from the root. The first says which machine it is, if it isn't this one.
pub(crate) fn crumbs(deep: &Place, home: Option<&Place>) -> Vec<(String, Place)> {
    let home = home.filter(|home| !home.is_root() && deep.is_under(home));
    let mut places = vec![deep.clone()];
    while let Some(last) = places.last()
        && !last.is_root()
        && Some(last) != home
    {
        places.push(last.parent());
    }
    let first = places.len().saturating_sub(1);
    let label = |(at, place): (usize, &Place)| {
        let host = place.host().filter(|_| at == first);
        match host {
            Some(host) if home.is_some() => format!("{}: {}", host.as_str(), place.shown_name()),
            Some(host) => host.as_str().to_owned(),
            None if at == first && home.is_none() => "File System".to_owned(),
            None => place.shown_name(),
        }
    };
    let crumb = |(at, place): (usize, &Place)| (label((at, place)), place.clone());
    let mut crumbs: Vec<_> = places.iter().enumerate().map(crumb).collect();
    crumbs.reverse();
    crumbs
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use logic::Host;

    use super::*;

    fn labels(deep: &Place, home: Option<&Place>) -> String {
        let labels: Vec<_> = crumbs(deep, home).into_iter().map(|(label, _)| label).collect();
        labels.join("|")
    }

    #[test]
    fn it_starts_at_home_or_at_the_root() {
        let place = |path: &str| Place::here(Path::new(path)).expect("a place");
        let home = place("/home/me");
        assert_eq!(labels(&place("/home/me/a/b"), Some(&home)), "me|a|b");
        assert_eq!(labels(&home, Some(&home)), "me");
        assert_eq!(labels(&place("/usr/lib"), Some(&home)), "File System|usr|lib");
        assert_eq!(labels(&place("/home/me"), Some(&place("/"))), "File System|home|me");
        let host = Host::new("ws").expect("a host");
        let there = |path: &str| Place::there(&host, Path::new(path)).expect("a place");
        assert_eq!(labels(&there("/home/me/a"), Some(&there("/home/me"))), "ws: me|a");
        assert_eq!(labels(&there("/home/me/a"), None), "ws|home|me|a");
        // Another machine's home is somewhere else.
        assert_eq!(labels(&there("/home/me/a"), Some(&home)), "ws|home|me|a");
    }
}
