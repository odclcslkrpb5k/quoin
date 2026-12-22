# Rust packages Quoin uses, and why each is acceptable

Exact versions in `Cargo.toml`, checksums in `Cargo.lock`. `./build advisories`, run whenever they
change, looks up known vulnerabilities and refuses a release less than a week old.

| Package | For | Unsafe code | Also brings in | Read |
|---|---|---|---|---|
| `paranoid-png`, `paranoid-inflate` (one commit) | PNG icons; gzip in squashfs | none, forbidden | `paranoid-pixels` | their interfaces; the user's own, to the same standard |
| `resvg` 0.51.0 | SVG icons | none itself; `tiny-skia` 151 places, `fearless_simd` 105, `bytemuck` 318 | 29 packages | what it can load: files named in the SVG, by default, so both its resolvers are replaced |
| `seccompiler` 0.5.0 | the helper's system-call filter | 4 places | nothing | its interface; Jackstay uses it |
| `rustix` 1.1.6 | file operations; watching folders; running programs; the helper's limits | its purpose: system calls | `linux-raw-sys`, `bitflags`, `errno` | its interface; Jackstay and Cartouche use it |
| `libc` 0.2.191 | system calls' numbers | not called | nothing | names only |
| `tz-rs` 0.7.3 | the date in the trash and the times in Properties, by the clock on the wall | none, forbidden | nothing | its interface; it reads `/etc/localtime` or what `TZ` names, in a job's thread |
| `unicode-normalization` 0.1.26 | sorting names with accents | 4 places, all for Korean letters: taking them apart (which file names reach) and joining them (not called) | `tinyvec` (none, forbidden) | those 4 places: a number made into a letter after its range was checked |
| `ruzstd` 0.9.1 | zstd in squashfs | 39 places, 37 of them in its ring buffer | nothing | how it limits memory, its one-call decoder, the ring buffer's `Drop` |
| `xz4rust` 0.2.3 | xz in squashfs | none: feature `no_unsafe` denies it | nothing | its interface and how it limits the dictionary |
| `libfuzzer-sys` 0.4.13 | fuzzing only | not shipped | 6 packages | nothing; the sister projects use it. The gate's licence check leaves it out |
| `proptest` 1.12.0 | tests only | not shipped | 11 packages | the standard's starter uses it |

**None of other people's has been read in full.** They decode strangers' files, so they run only in
`quoin-appimage`, which by then can read that one file, write its answer and exit
(`crates/helper/src/confine.rs`), in 512 MiB and 10 seconds. A squashfs image gets less: 8 MiB of
history and 64 MiB of output.

- **zstd checksums aren't verified:** that is `ruzstd`'s `hash` feature, another package. mksquashfs
  writes none.
- **Considered for D-Bus:** `zbus`, the usual one, is written for async programs and brings dozens of packages;
  `dbus` is a wrapper around a C library. Quoin makes five kinds of call, so it has its own client
  (`crates/dbus`, about 900 lines, fuzzed, tested against the real `dbus-daemon`).
- **Considered for xz:** `lzma-rust2`, far more widely used, but a release most weeks (the newest two
  days old) and four times the code. `lzma-rs`: last released in January 2023.
- **SVG text isn't drawn:** `resvg`'s `text` feature needs the system's fonts, which the helper can't
  open, and 6 more packages.
- **Licences:** all permissive (`deny.toml`), and all want their notices passed on with a release.
- **glibc is inside `quoin-serve`** (`tools/static-server`), as that runs on other machines with other
  versions of it, or none. Its LGPL lets a program do that if whoever has it can put in another glibc:
  the public source and that script do, and `third-party-licences.txt` says so and has the licence.
