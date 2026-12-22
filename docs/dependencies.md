# Rust packages Quoin uses, and why each is acceptable

Exact versions in `Cargo.toml`, checksums in `Cargo.lock`. None is under two months old when adopted.
`./build advisories` looks up known vulnerabilities.

| Package | For | Unsafe code | Also brings in | Read |
|---|---|---|---|---|
| `miniz_oxide` 0.9.1 | gzip in squashfs | none, forbidden | `adler2` | its interface and features |
| `ruzstd` 0.9.1 | zstd in squashfs | 39 places, 37 of them in its ring buffer | nothing | how it limits memory, its one-call decoder, the ring buffer's `Drop` |
| `xz4rust` 0.2.3 | xz in squashfs | none: feature `no_unsafe` denies it | nothing | its interface and how it limits the dictionary |
| `proptest` 1.12.0 | tests only | not shipped | 11 packages | the standard's starter uses it |

**None has been read in full.** They decode strangers' files, so they run only inside a confined helper
process (R1), and within limits set by us: 8 MiB of history and 64 MiB of output for each image.

- **zstd checksums aren't verified:** that is `ruzstd`'s `hash` feature, another package. mksquashfs
  writes none.
- **Considered for xz:** `lzma-rust2`, far more widely used, but a release most weeks (the newest two
  days old) and four times the code. `lzma-rs`: last released in January 2023.
