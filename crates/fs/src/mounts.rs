//! Is there a trash on this disk? `GLib`'s rules (2.88), which every other desktop program follows:
//! none on the system's own mounts, unless `/etc/fstab` says so with `x-gvfs-trash`.

/// Kinds of filesystem that hold no user's files, or aren't one disk: `GLib`'s list.
const SYSTEM_KINDS: [&str; 42] = [
    "adfs",
    "afs",
    "auto",
    "autofs",
    "autofs4",
    "cgroup",
    "cgroup2",
    "configfs",
    "cxfs",
    "debugfs",
    "devfs",
    "devpts",
    "devtmpfs",
    "ecryptfs",
    "fdescfs",
    "fuse.gvfsd-fuse",
    "fuse.portal",
    "fusectl",
    "gfs",
    "gfs2",
    "gpfs",
    "hugetlbfs",
    "kernfs",
    "linprocfs",
    "linsysfs",
    "lustre",
    "lustre_lite",
    "mfs",
    "mqueue",
    "ncpfs",
    "nfsd",
    "nullfs",
    "ocfs2",
    "overlay",
    "proc",
    "procfs",
    "pstore",
    "ptyfs",
    "rootfs",
    "rpc_pipefs",
    "securityfs",
    "selinuxfs",
];
/// The rest of it, apart only because of the width of this file.
const MORE_SYSTEM_KINDS: [&str; 3] = ["sysfs", "tmpfs", "usbfs"];
/// Devices that are none: `GLib`'s list.
const SYSTEM_DEVICES: [&str; 6] = ["/dev/loop", "/dev/vn", "devpts", "nfsd", "none", "sunrpc"];
/// Where parts of the system are mounted: `GLib`'s list, without those of other systems.
const SYSTEM_PLACES: [&str; 32] = [
    "/",
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/home",
    "/lib",
    "/lib64",
    "/libexec",
    "/live/cow",
    "/live/image",
    "/media",
    "/mnt",
    "/net",
    "/opt",
    "/proc",
    "/root",
    "/run",
    "/sbin",
    "/srv",
    "/sys",
    "/tmp",
    "/usr",
    "/usr/local",
    "/usr/src",
    "/var",
    "/var/crash",
    "/var/local",
    "/var/log",
    "/var/log/audit",
    "/var/mail",
    "/var/tmp",
];

/// The kernel writes a space, tab, newline or backslash as `\` and three octal digits.
fn unescape(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&byte, after)) = rest.split_first() {
        let code = after.first_chunk::<3>().filter(|_| byte == b'\\');
        let code = code.and_then(|digits| std::str::from_utf8(digits).ok());
        let code = code.and_then(|digits| u8::from_str_radix(digits, 8).ok());
        out.push(code.unwrap_or(byte));
        rest = if code.is_some() { after.get(3..).unwrap_or_default() } else { after };
    }
    out
}

fn fields(line: &[u8]) -> Vec<&[u8]> {
    line.split(|byte| matches!(byte, b' ' | b'\t')).filter(|field| !field.is_empty()).collect()
}

/// What `fstab` says of the mount at `place`: `Some(true)` for `x-gvfs-trash`.
fn wish(fstab: &[u8], place: &[u8]) -> Option<bool> {
    let options = fstab.split(|&byte| byte == b'\n').find_map(|line| {
        let fields = fields(line);
        let is_it = fields.get(1).is_some_and(|field| unescape(field) == place);
        fields.get(3).copied().filter(|_| is_it && !line.starts_with(b"#"))
    })?;
    let has = |option: &[u8]| options.split(|&byte| byte == b',').any(|one| one == option);
    if has(b"x-gvfs-trash") {
        Some(true)
    } else if has(b"x-gvfs-notrash") {
        Some(false)
    } else {
        None
    }
}

/// May there be a trash on what is mounted at `place`? `mountinfo` is `/proc/self/mountinfo`.
pub(crate) fn may_have_trash(mountinfo: &[u8], fstab: &[u8], place: &[u8]) -> bool {
    // "36 35 98:0 /root /place rw,noatime shared:1 - ext4 /dev/sda1 rw": the last one is on top.
    let found = mountinfo.split(|&byte| byte == b'\n').rev().find_map(|line| {
        let fields = fields(line);
        let (&root, &at) = (fields.get(3)?, fields.get(4)?);
        let dash = fields.iter().position(|field| *field == b"-")?;
        let after = fields.get(dash..)?;
        let (&kind, &device) = (after.get(1)?, after.get(2)?);
        (unescape(at) == place).then_some((root, kind, device))
    });
    let Some((root, kind, device)) = found else {
        return false;
    };
    if let Some(wish) = wish(fstab, place) {
        return wish;
    }
    let is_in = |list: &[&str], what: &[u8]| list.iter().any(|one| one.as_bytes() == what);
    let is_system = is_in(&SYSTEM_KINDS, kind)
        || is_in(&MORE_SYSTEM_KINDS, kind)
        || is_in(&SYSTEM_DEVICES, device)
        || is_in(&SYSTEM_PLACES, place)
        || [&b"/dev/"[..], b"/proc/", b"/sys/"].iter().any(|start| place.starts_with(start))
        || place.ends_with(b"/.gvfs")
        // Part of a filesystem that is mounted elsewhere as well.
        || root != b"/";
    !is_system
}

#[cfg(test)]
mod tests {
    use super::may_have_trash;

    const MOUNTS: &[u8] = b"\
22 1 8:2 / / rw shared:1 - ext4 /dev/sda2 rw
40 22 0:35 / /tmp rw,nosuid shared:2 - tmpfs tmpfs rw
50 22 8:17 / /media/me/My\\040Stick rw,nosuid shared:3 - vfat /dev/sdb1 rw
51 22 8:33 / /data rw shared:4 - ext4 /dev/sdc1 rw
52 22 8:33 /part /bound rw shared:4 - ext4 /dev/sdc1 rw
53 22 0:50 / /far rw - nfs4 server:/export rw
54 22 0:51 / /over rw - ext4 /dev/sdd1 rw
55 54 0:52 / /over rw - tmpfs tmpfs rw
";

    #[test]
    fn disks_of_the_user_have_a_trash_and_the_system_has_none() {
        let may = |place: &str| may_have_trash(MOUNTS, b"", place.as_bytes());
        assert!(may("/media/me/My Stick"));
        assert!(may("/data"));
        assert!(may("/far"));
        assert!(!may("/"), "a place of the system");
        assert!(!may("/tmp"), "a kind of the system");
        assert!(!may("/bound"), "part of another mount");
        assert!(!may("/over"), "what is on top counts");
        assert!(!may("/nowhere"), "not a mount");
        assert!(!may_have_trash(b"nonsense\n\n - \n", b"", b"/data"));
    }

    #[test]
    fn fstab_has_the_last_word() {
        let fstab = b"# /dev/x /far ext4 x-gvfs-notrash\n\
            /dev/sda2 / ext4 defaults,x-gvfs-trash 0 1\n\
            /dev/sdc1\t/data\text4\tx-gvfs-notrash 0 2\n";
        assert!(may_have_trash(MOUNTS, fstab, b"/"));
        assert!(!may_have_trash(MOUNTS, fstab, b"/data"));
        assert!(may_have_trash(MOUNTS, fstab, b"/far"), "a comment says nothing");
    }
}
