//! Which Linux this may run on. The program brings its own C library, so nothing else keeps it from
//! starting on one that is too old for it.

use std::ffi::CStr;

/// Before 5.8, `syncfs` keeps quiet about data that couldn't be written (syncfs(2)), and a move
/// deletes the original on its word. `pidfd_open`, which programs are waited for with, is of 5.3.
const OLDEST: (u32, u32) = (5, 8);

/// The first two numbers of a release such as `7.0.0-44-generic` or `6.6.87.2-microsoft-standard`.
fn version(release: &str) -> Option<(u32, u32)> {
    let mut numbers = release.split('.').map(|part| {
        let end = part.find(|c: char| !c.is_ascii_digit()).unwrap_or(part.len());
        part.get(..end)?.parse().ok()
    });
    Some((numbers.next()??, numbers.next()??))
}

/// Why this program won't serve on that release of Linux; `None` if it will.
pub(crate) fn refusal(release: &CStr) -> Option<String> {
    let release = release.to_string_lossy();
    if version(&release).is_some_and(|version| version >= OLDEST) {
        return None;
    }
    let (major, minor) = OLDEST;
    Some(format!("Linux {release} is too old here: Quoin needs {major}.{minor} or newer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_linux_that_reports_lost_writes_will_do() {
        for good in
            [c"5.8.0", c"5.8", c"5.10.0-28-amd64", c"7.0.0-44-generic", c"6.6.87.2-microsoft"]
        {
            assert_eq!(refusal(good), None, "{good:?}");
        }
        for bad in
            [c"5.7.19", c"4.18.0-553.el8", c"3.10.0", c"2.6.60", c"", c"5", c"x.8", c"-5.9", c"5.x"]
        {
            assert!(refusal(bad).is_some(), "{bad:?}");
        }
    }
}
