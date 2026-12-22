//! The machines that `~/.ssh/config` names, to be offered where a place is typed.

use crate::Host;

/// The names after `Host` in `text`, each once, without patterns and what isn't for ssh. Everything
/// else in there is ssh's business.
#[must_use]
pub fn ssh_hosts(text: &str) -> Vec<Host> {
    let mut hosts = Vec::new();
    for line in text.lines() {
        // "Host a b c" or "Host=a b", the keyword in any case.
        let line = line.trim_start_matches([' ', '\t']);
        let Some((keyword, names)) = line.split_at_checked("host".len()) else { continue };
        if !keyword.eq_ignore_ascii_case("host") || !names.starts_with([' ', '\t', '=']) {
            continue;
        }
        let names = names.trim_start_matches([' ', '\t']);
        let names = names.strip_prefix('=').unwrap_or(names);
        let names = names.split([' ', '\t', '\r']).filter(|name| !name.is_empty());
        for name in names.take_while(|name| !name.starts_with('#')) {
            let is_pattern = name.contains(['*', '?', '!']);
            let host = Host::new(name).filter(|host| !is_pattern && !hosts.contains(host));
            hosts.extend(host);
        }
    }
    hosts
}
