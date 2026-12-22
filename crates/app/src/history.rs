//! Where a tab was, for going back and forward.

use logic::Place;

/// How many places are remembered, each way.
const LONGEST: usize = 100;

/// The most recent are last.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
}

fn push(places: &mut Vec<Place>, place: Place) {
    if places.len() >= LONGEST {
        places.remove(0);
    }
    places.push(place);
}

impl History {
    /// Notes that `from` was left for somewhere new.
    pub(crate) fn leave(&mut self, from: Place) {
        push(&mut self.back, from);
        self.forward.clear();
    }

    /// Where back goes to from `here`.
    pub(crate) fn go_back(&mut self, here: &Place) -> Option<Place> {
        let place = self.back.pop()?;
        push(&mut self.forward, here.clone());
        Some(place)
    }

    /// Where forward goes to from `here`.
    pub(crate) fn go_forward(&mut self, here: &Place) -> Option<Place> {
        let place = self.forward.pop()?;
        push(&mut self.back, here.clone());
        Some(place)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn place(path: &str) -> Place {
        Place::here(Path::new(path)).expect("a place")
    }

    #[test]
    fn back_and_forward_undo_each_other() {
        let mut history = History::default();
        assert_eq!(history.go_back(&place("/")), None);
        history.leave(place("/a"));
        history.leave(place("/b"));
        assert_eq!(history.go_back(&place("/c")), Some(place("/b")));
        assert_eq!(history.go_back(&place("/b")), Some(place("/a")));
        assert_eq!(history.go_back(&place("/a")), None);
        assert_eq!(history.go_forward(&place("/a")), Some(place("/b")));
        // Somewhere new: there is no forward any more.
        history.leave(place("/b"));
        assert_eq!(history.go_forward(&place("/d")), None);
        assert_eq!(history.go_back(&place("/d")), Some(place("/b")));
    }

    #[test]
    fn it_forgets_the_oldest() {
        let mut history = History::default();
        for number in 0..=LONGEST {
            history.leave(place(&format!("/{number}")));
        }
        let mut here = place("/here");
        let mut steps = 0;
        while let Some(place) = history.go_back(&here) {
            here = place;
            steps += 1;
        }
        assert_eq!((steps, here), (LONGEST, place("/1")));
    }
}
