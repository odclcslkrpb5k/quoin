//! Which machine this is.

/// The longest id that is passed on; they have 32 characters.
const MACHINE_ID_MAX: usize = 64;

/// What the machine calls itself; empty if it doesn't.
#[must_use]
pub fn machine_id() -> String {
    let id = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    let id = id.trim();
    let is_one = id.len() <= MACHINE_ID_MAX && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    if is_one { id.to_owned() } else { String::new() }
}
