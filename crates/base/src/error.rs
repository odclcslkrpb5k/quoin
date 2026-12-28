//! A failure: what kind it is, for a program to act on, and what to tell the user.

use std::fmt;

/// Kinds of failure. The numbers and names are those of `GLib`'s `GIOErrorEnum`, because the protocol
/// between two Quoins sends the number, and either end may be an older one, in C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Failed,
    NotFound,
    Exists,
    IsDirectory,
    NotDirectory,
    NotEmpty,
    NotRegularFile,
    FilenameTooLong,
    InvalidFilename,
    TooManyLinks,
    NoSpace,
    InvalidArgument,
    PermissionDenied,
    NotSupported,
    Closed,
    Cancelled,
    ReadOnly,
    TimedOut,
    Busy,
    WouldBlock,
    HostNotFound,
    TooManyOpenFiles,
    AddressInUse,
    InvalidData,
    HostUnreachable,
    NetworkUnreachable,
    ConnectionRefused,
    BrokenPipe,
    NotConnected,
    MessageTooLarge,
    NoSuchDevice,
    DestinationUnset,
}

/// Each kind with its number and name. Those of `GLib`'s that are missing have no use here, and are
/// taken for `Failed` when they arrive.
const KINDS: [(Kind, u32, &str); 32] = [
    (Kind::Failed, 0, "failed"),
    (Kind::NotFound, 1, "not-found"),
    (Kind::Exists, 2, "exists"),
    (Kind::IsDirectory, 3, "is-directory"),
    (Kind::NotDirectory, 4, "not-directory"),
    (Kind::NotEmpty, 5, "not-empty"),
    (Kind::NotRegularFile, 6, "not-regular-file"),
    (Kind::FilenameTooLong, 9, "filename-too-long"),
    (Kind::InvalidFilename, 10, "invalid-filename"),
    (Kind::TooManyLinks, 11, "too-many-links"),
    (Kind::NoSpace, 12, "no-space"),
    (Kind::InvalidArgument, 13, "invalid-argument"),
    (Kind::PermissionDenied, 14, "permission-denied"),
    (Kind::NotSupported, 15, "not-supported"),
    (Kind::Closed, 18, "closed"),
    (Kind::Cancelled, 19, "cancelled"),
    (Kind::ReadOnly, 21, "read-only"),
    (Kind::TimedOut, 24, "timed-out"),
    (Kind::Busy, 26, "busy"),
    (Kind::WouldBlock, 27, "would-block"),
    (Kind::HostNotFound, 28, "host-not-found"),
    (Kind::TooManyOpenFiles, 31, "too-many-open-files"),
    (Kind::AddressInUse, 33, "address-in-use"),
    (Kind::InvalidData, 35, "invalid-data"),
    (Kind::HostUnreachable, 37, "host-unreachable"),
    (Kind::NetworkUnreachable, 38, "network-unreachable"),
    (Kind::ConnectionRefused, 39, "connection-refused"),
    (Kind::BrokenPipe, 44, "broken-pipe"),
    (Kind::NotConnected, 45, "not-connected"),
    (Kind::MessageTooLarge, 46, "message-too-large"),
    (Kind::NoSuchDevice, 47, "no-such-device"),
    (Kind::DestinationUnset, 48, "destination-unset"),
];

impl Kind {
    /// The number the protocol sends.
    #[must_use]
    pub fn code(self) -> u32 {
        KINDS.iter().find(|entry| entry.0 == self).map_or(0, |entry| entry.1)
    }

    /// `GLib`'s name for it.
    #[must_use]
    pub fn name(self) -> &'static str {
        KINDS.iter().find(|entry| entry.0 == self).map_or("failed", |entry| entry.2)
    }

    #[must_use]
    pub fn from_code(code: u32) -> Self {
        KINDS.iter().find(|entry| entry.1 == code).map_or(Self::Failed, |entry| entry.0)
    }

    /// The kind of an errno, as `g_io_error_from_errno` has it.
    #[must_use]
    pub const fn from_errno(errno: i32) -> Self {
        match errno {
            libc::EEXIST => Self::Exists,
            libc::EISDIR => Self::IsDirectory,
            libc::EACCES | libc::EPERM => Self::PermissionDenied,
            libc::ENAMETOOLONG => Self::FilenameTooLong,
            libc::ENOENT => Self::NotFound,
            libc::ENOTDIR => Self::NotDirectory,
            libc::ENXIO => Self::NotRegularFile,
            libc::ENODEV => Self::NoSuchDevice,
            libc::EROFS => Self::ReadOnly,
            libc::ETXTBSY | libc::EBUSY => Self::Busy,
            libc::ELOOP | libc::EMLINK => Self::TooManyLinks,
            libc::ENOSPC | libc::ENOMEM => Self::NoSpace,
            libc::EMFILE | libc::ENFILE => Self::TooManyOpenFiles,
            libc::EINVAL | libc::ENOTSOCK => Self::InvalidArgument,
            libc::EPIPE | libc::ECONNRESET => Self::BrokenPipe,
            libc::EAGAIN => Self::WouldBlock,
            libc::ENOSYS
            | libc::EOPNOTSUPP
            | libc::EPROTONOSUPPORT
            | libc::ESOCKTNOSUPPORT
            | libc::EPFNOSUPPORT
            | libc::EAFNOSUPPORT => Self::NotSupported,
            libc::ENOMSG | libc::ENODATA | libc::EBADMSG => Self::InvalidData,
            libc::ECANCELED => Self::Cancelled,
            libc::ENOTEMPTY => Self::NotEmpty,
            libc::ETIMEDOUT => Self::TimedOut,
            libc::EADDRINUSE => Self::AddressInUse,
            libc::EHOSTUNREACH => Self::HostUnreachable,
            libc::ENETUNREACH | libc::ENETDOWN => Self::NetworkUnreachable,
            libc::ECONNREFUSED | libc::EADDRNOTAVAIL => Self::ConnectionRefused,
            libc::ENOTCONN => Self::NotConnected,
            libc::EDESTADDRREQ => Self::DestinationUnset,
            libc::EMSGSIZE => Self::MessageTooLarge,
            _ => Self::Failed,
        }
    }
}

/// A failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: Kind,
    pub text: String,
}

impl Error {
    #[must_use]
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into() }
    }

    /// What the system says of an errno.
    #[must_use]
    pub fn from_errno(errno: i32) -> Self {
        let text = std::io::Error::from_raw_os_error(errno).to_string();
        // std adds the number, which tells the user nothing.
        let text = text.split_once(" (os error").map_or(text.as_str(), |(words, _)| words);
        Self::new(Kind::from_errno(errno), text)
    }

    #[must_use]
    pub fn cancelled() -> Self {
        Self::new(Kind::Cancelled, "Cancelled")
    }

    /// The same failure, with what was being done in front: "Can't read a.txt: Permission denied".
    #[must_use]
    pub fn during(self, what: &str) -> Self {
        Self { kind: self.kind, text: format!("{what}: {}", self.text) }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Error {}
