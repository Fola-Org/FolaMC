//! The version ranges mod manifests use (Cargo's rules): `^1.2`, `=1.2.3`,
//! `~1.2`, `>=1, <2`, `*`.

use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SemVer {
    core: [u64; 3],
    pre: Vec<PreRelease>,
}

/// Numbers sort before words, as the derive's variant order has it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PreRelease {
    Number(u64),
    Word(String),
}

impl SemVer {
    /// `1.2.3-rc.1+build`; missing minor and patch count as 0.
    pub(crate) fn parse(text: &str) -> Option<SemVer> {
        let partial = Partial::parse(text)?;
        Some(partial.floor())
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core.cmp(&other.core).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            }
        })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug)]
struct Partial {
    major: u64,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: Vec<PreRelease>,
}

impl Partial {
    fn parse(text: &str) -> Option<Partial> {
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, pre.split('.').map(pre_release).collect::<Option<_>>()?),
            None => (text, Vec::new()),
        };
        let mut numbers = core.split('.');
        let major = number(numbers.next()?)?;
        let minor = part(numbers.next())?;
        let patch = part(numbers.next())?;
        let gap = minor.is_none() && patch.is_some();
        if numbers.next().is_some() || gap {
            return None;
        }
        Some(Partial { major, minor, patch, pre })
    }

    fn floor(&self) -> SemVer {
        SemVer {
            core: [self.major, self.minor.unwrap_or(0), self.patch.unwrap_or(0)],
            pre: self.pre.clone(),
        }
    }

    /// The first version past everything this partial version names.
    fn next(&self) -> Option<SemVer> {
        Some(release(match (self.minor, self.patch) {
            (None, _) => [self.major.checked_add(1)?, 0, 0],
            (Some(minor), None) => [self.major, minor.checked_add(1)?, 0],
            (Some(minor), Some(patch)) => [self.major, minor, patch.checked_add(1)?],
        }))
    }

    /// The first version `^` no longer accepts.
    fn caret_end(&self) -> Option<SemVer> {
        Some(release(match (self.major, self.minor, self.patch) {
            (0, Some(0), Some(patch)) => [0, 0, patch.checked_add(1)?],
            (0, Some(minor), _) => [0, minor.checked_add(1)?, 0],
            (major, _, _) => [major.checked_add(1)?, 0, 0],
        }))
    }

    fn tilde_end(&self) -> Option<SemVer> {
        let minor = Partial { patch: None, ..self.clone() };
        minor.next()
    }
}

fn release(core: [u64; 3]) -> SemVer {
    SemVer { core, pre: Vec::new() }
}

fn number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if digits { text.parse().ok() } else { None }
}

/// None inside: the part is missing or a wildcard.
fn part(text: Option<&str>) -> Option<Option<u64>> {
    match text {
        None | Some("*" | "x" | "X") => Some(None),
        Some(text) => number(text).map(Some),
    }
}

fn pre_release(text: &str) -> Option<PreRelease> {
    if let Some(n) = number(text) {
        return Some(PreRelease::Number(n));
    }
    let word = !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    word.then(|| PreRelease::Word(text.to_owned()))
}

/// A parsed range; every comparator must hold.
#[derive(Clone, Debug)]
pub(crate) struct Range(Vec<Comparator>);

#[derive(Clone, Debug)]
struct Comparator {
    from: Option<SemVer>,
    until: Option<SemVer>,
    /// The version it names, when that is a pre-release.
    pre: Option<SemVer>,
}

impl Range {
    /// Empty text and `*` accept any version. None: not a version range.
    pub(crate) fn parse(text: &str) -> Option<Range> {
        let text = text.trim();
        if matches!(text, "" | "*") {
            return Some(Range(Vec::new()));
        }
        text.split(',')
            .map(|part| Comparator::parse(part.trim()))
            .collect::<Option<_>>()
            .map(Range)
    }

    pub(crate) fn matches(&self, version: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let Some(version) = SemVer::parse(version) else {
            return false;
        };
        let pre_release_named = version.pre.is_empty()
            || self
                .0
                .iter()
                .any(|c| c.pre.as_ref().is_some_and(|pre| pre.core == version.core));
        pre_release_named && self.0.iter().all(|c| c.accepts(&version))
    }
}

impl Comparator {
    fn parse(text: &str) -> Option<Comparator> {
        let operators = [">=", "<=", ">", "<", "=", "^", "~"];
        let operator = operators.into_iter().find(|op| text.starts_with(op));
        let partial = Partial::parse(text[operator.map_or(0, str::len)..].trim_start())?;
        let floor = partial.floor();
        let named = !partial.pre.is_empty();
        let past = if named { just_after(&floor) } else { partial.next()? };
        let (from, until) = match operator {
            Some(">=") => (Some(floor.clone()), None),
            Some(">") => (Some(past), None),
            Some("<") => (None, Some(floor.clone())),
            Some("<=") => (None, Some(past)),
            Some("=") => (Some(floor.clone()), Some(past)),
            Some("~") => (Some(floor.clone()), Some(partial.tilde_end()?)),
            _ => (Some(floor.clone()), Some(partial.caret_end()?)),
        };
        Some(Comparator { from, until, pre: named.then_some(floor) })
    }

    fn accepts(&self, version: &SemVer) -> bool {
        self.from.as_ref().map_or(true, |from| version >= from)
            && self.until.as_ref().map_or(true, |until| version < until)
    }
}

/// The smallest version greater than a pre-release.
fn just_after(version: &SemVer) -> SemVer {
    let mut pre = version.pre.clone();
    pre.push(PreRelease::Number(0));
    SemVer { core: version.core, pre }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_follow_cargo() {
        let accepts = [
            ("", "anything"),
            ("*", "0.1.0"),
            ("^1", "1.9.2"),
            ("1.2", "1.3.0"),
            ("^0.4", "0.4.9"),
            ("^0.29.2-h1", "0.29.2-h1"),
            ("^0.29.2-h1", "0.29.2-h2"),
            ("^0.29.2-h1", "0.29.3"),
            ("=1.8.4-horizon.20261220.1", "1.8.4-horizon.20261220.1"),
            ("=0.4", "0.4.7"),
            (">=1.0.0", "2.0.0"),
            (">1.0.0", "1.0.1"),
            ("<=1.2", "1.2.9"),
            (">=1, <2", "1.5"),
            ("~1.2.3", "1.2.9"),
            ("1.*", "1.7.0"),
        ];
        for (range, version) in accepts {
            assert!(Range::parse(range).unwrap().matches(version), "{range} {version}");
        }
        let refuses = [
            ("^1", "2.0.0"),
            ("^0.4", "0.5.0"),
            ("^0.0.3", "0.0.4"),
            ("^0.29.2-h1", "0.29.3-h1"),
            ("^0.29.2-h2", "0.29.2-h1"),
            ("=1.8.4-horizon.20261220.1", "1.8.4-horizon.20261220.2"),
            ("=1.2.3", "1.2.4"),
            (">1.0.0", "1.0.0"),
            ("^1", "1.0.0-beta"),
            ("^1", "2.0.0-beta"),
            ("~1.2.3", "1.3.0"),
            ("^1", "nightly"),
        ];
        for (range, version) in refuses {
            assert!(!Range::parse(range).unwrap().matches(version), "{range} {version}");
        }
        for bad in ["one", "^", "1..2", ">=1 <2", "1.2.3.4"] {
            assert!(Range::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn versions_order_by_precedence() {
        let sorted = ["0.9", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-beta.2", "1.0.0-beta.11", "1", "1.0.1"];
        for pair in sorted.windows(2) {
            assert!(SemVer::parse(pair[0]) < SemVer::parse(pair[1]), "{pair:?}");
        }
    }
}
