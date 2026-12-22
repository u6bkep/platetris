//! The app's places (`docs/design.md` section 8), and how each is written
//! in the address: `#/` with nothing open, `#/bed/2` for the second bed of
//! the open project.

/// A place in the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Nothing open: drop a project, or browse for one.
    Start,
    /// A bed of the open project, the first being 0.
    Bed(usize),
}

impl Route {
    pub const HOME: Route = Route::Start;
}

/// The place a path names, if it names one. A bed is written from 1, as
/// the slicers number theirs.
pub fn parse(path: &str) -> Option<Route> {
    let mut parts = path.trim_matches('/').split('/').filter(|part| !part.is_empty());
    let route = match (parts.next(), parts.next()) {
        (None, _) => Route::Start,
        (Some("bed"), Some(number)) => Route::Bed(number.parse::<usize>().ok()?.checked_sub(1)?),
        _ => return None,
    };
    parts.next().is_none().then_some(route)
}

/// A place's path.
pub fn path(route: &Route) -> String {
    match route {
        Route::Start => "/".into(),
        Route::Bed(bed) => format!("/bed/{}", bed + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_its_path_and_back() {
        for route in [Route::Start, Route::Bed(0), Route::Bed(8)] {
            assert_eq!(parse(&path(&route)), Some(route));
        }
        assert_eq!(path(&Route::Bed(1)), "/bed/2");
        assert_eq!(parse(""), Some(Route::Start));
        assert_eq!(parse("/bed/1/"), Some(Route::Bed(0)));
    }

    #[test]
    fn what_names_no_place_is_none() {
        for path in ["/bed", "/bed/0", "/bed/x", "/bed/1/more", "/orders", "/bed/-1"] {
            assert_eq!(parse(path), None, "{path}");
        }
    }
}
