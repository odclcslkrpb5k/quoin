//! Images made by mksquashfs, read back; hostile and damaged ones, refused.

// A module of tests, so that clippy.toml's exemptions reach its helpers too.
#[cfg(test)]
mod images {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use squashfs::{Error, Image, LINKS_MAX, ReadAt};

    /// The files' bytes, somewhere past the start of a bigger file, as in an `AppImage`.
    #[derive(Debug)]
    struct Bytes<'a>(&'a [u8]);

    impl ReadAt for Bytes<'_> {
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> bool {
            let from = usize::try_from(offset).ok().and_then(|from| self.0.get(from..));
            let Some(bytes) = from.and_then(|rest| rest.get(..buf.len())) else {
                return false;
            };
            buf.copy_from_slice(bytes);
            true
        }
    }

    fn open(bytes: &[u8]) -> Result<Image<Bytes<'_>>, Error> {
        Image::open(Bytes(bytes), 0, u64::try_from(bytes.len()).unwrap_or(u64::MAX))
    }

    /// A folder that goes when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("squashfs-{name}-{}", std::process::id()));
            fs::create_dir_all(path.join("tree")).unwrap();
            Self(path)
        }

        fn tree(&self) -> PathBuf {
            self.0.join("tree")
        }

        fn file(&self, path: &str, bytes: &[u8]) {
            let path = self.tree().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }

        fn link(&self, path: &str, target: &str) {
            symlink(target, self.tree().join(path)).unwrap();
        }

        fn image(&self, compression: &str, options: &[&str]) -> Vec<u8> {
            let image = self.0.join("image");
            let made = Command::new("mksquashfs")
                .args([self.tree().as_path(), image.as_path(), Path::new("-comp")])
                .args([compression, "-noappend", "-quiet", "-all-root", "-no-progress"])
                .args(["-processors", "1"])
                .args(options)
                .output()
                .unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            fs::read(image).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    /// Bytes that compress, but not to nothing.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_u32;
        let next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[1] & 0x0f
        };
        std::iter::repeat_with(next).take(len).collect()
    }

    const EVERY_COMPRESSION: [&str; 3] = ["gzip", "xz", "zstd"];

    #[test]
    fn files_come_back_whatever_the_compression_and_layout() {
        let folder = Folder::new("layouts");
        let big = noise(3 * 4096 + 1234); // three blocks of the smallest kind, and a tail
        let mut holes = vec![0; 5 * 4096];
        holes.extend_from_slice(b"end");
        folder.file("usr/lib/big", &big);
        folder.file("usr/lib/holes", &holes);
        folder.file("usr/lib/exact", &noise(8192));
        folder.file("empty", b"");
        for number in 0..700 {
            // Enough names that the tables take more than one block.
            folder.file(&format!("usr/many/a rather long name, number {number}"), b"x");
        }
        for compression in EVERY_COMPRESSION {
            for options in [
                &["-b", "4096"][..],
                &["-b", "4096", "-no-fragments"],
                &["-b", "4096", "-always-use-fragments"],
                &["-b", "1M"],
                &["-noI", "-noD", "-noF"],
            ] {
                let bytes = folder.image(compression, options);
                let mut image = open(&bytes).unwrap();
                let what = format!("{compression} {options:?}");
                let mut read = |path: &str| image.read(path.as_bytes(), 1 << 20);
                assert_eq!(read("usr/lib/big").as_ref(), Ok(&big), "{what}");
                assert_eq!(read("usr/lib/holes").as_ref(), Ok(&holes), "{what}");
                assert_eq!(read("usr/lib/exact"), Ok(noise(8192)), "{what}");
                assert_eq!(read("empty"), Ok(vec![]), "{what}");
                assert_eq!(read("usr/many/a rather long name, number 699"), Ok(b"x".to_vec()));
                assert_eq!(read("usr/nothing"), Err(Error::NotFound));
                assert_eq!(image.root_names(), Ok(vec![b"empty".to_vec(), b"usr".to_vec()]));
            }
        }
    }

    #[test]
    fn a_file_over_the_limit_is_refused_and_one_at_it_is_not() {
        let folder = Folder::new("limit");
        folder.file("file", &noise(5000));
        let bytes = folder.image("gzip", &[]);
        let mut image = open(&bytes).unwrap();
        assert_eq!(image.read(b"file", 5000), Ok(noise(5000)));
        assert_eq!(image.read(b"file", 4999), Err(Error::TooBig));
    }

    #[test]
    fn links_are_followed_inside_the_image_only() {
        let folder = Folder::new("links");
        folder.file("usr/lib/file", b"contents");
        folder.link("up", "usr/share/../lib/./file");
        fs::create_dir_all(folder.tree().join("usr/share")).unwrap();
        folder.link("rooted", "/usr/lib/file"); // the image's top, not this machine's
        folder.link("folder", "usr//lib/");
        folder.link("usr/back", "../up");
        folder.link("out", "../../../etc/passwd");
        folder.link("loop1", "loop2");
        folder.link("loop2", "loop1");
        let bytes = folder.image("zstd", &[]);
        let mut image = open(&bytes).unwrap();
        for path in ["up", "rooted", "folder/file", "usr/back", "/usr/lib/file"] {
            assert_eq!(image.read(path.as_bytes(), 100), Ok(b"contents".to_vec()), "{path}");
        }
        for path in ["out", "loop1", "usr", "folder", "usr/lib/file/x", "../usr/lib/file", ""] {
            let read = image.read(path.as_bytes(), 100);
            assert!(matches!(read, Err(Error::Bad(_))), "{path}: {read:?}");
        }
    }

    #[test]
    fn as_many_links_as_allowed_and_no_more() {
        let folder = Folder::new("chain");
        folder.file("link0", b"x");
        for number in 0..=LINKS_MAX {
            folder.link(&format!("link{}", number + 1), &format!("link{number}"));
        }
        let bytes = folder.image("gzip", &[]);
        let mut image = open(&bytes).unwrap();
        let longest = format!("link{LINKS_MAX}");
        assert_eq!(image.read(longest.as_bytes(), 1), Ok(b"x".to_vec()));
        let longer = format!("link{}", LINKS_MAX + 1);
        assert_eq!(image.read(longer.as_bytes(), 1), Err(Error::Bad("too many symbolic links")));
    }

    #[test]
    fn what_is_decompressed_is_capped_in_all() {
        let folder = Folder::new("budget");
        folder.file("big", &noise(4 << 20));
        let bytes = folder.image("zstd", &["-b", "1M"]);
        let mut image = open(&bytes).unwrap();
        let reads = std::iter::repeat_with(|| image.read(b"big", 4 << 20));
        let whole = reads.take(100).take_while(Result::is_ok).count();
        assert!((14..=16).contains(&whole), "{whole} times 4 MiB, of 64");
        assert_eq!(image.read(b"big", 4 << 20), Err(Error::Bad("too much to decompress")));
    }

    /// Cut short anywhere, or a byte wrong anywhere: an answer or an error, and no panic, which
    /// would fail the test.
    #[test]
    fn a_damaged_image_ends_in_an_answer() {
        let folder = Folder::new("damaged");
        folder.file("usr/lib/big", &noise(3 * 4096 + 1234));
        folder.link("link", "usr/lib/big");
        for compression in EVERY_COMPRESSION {
            let good = folder.image(compression, &["-b", "4096"]);
            let (mut read, mut refused) = (0, 0);
            let mut try_one = |bytes: &[u8]| {
                let result = open(bytes).and_then(|mut image| {
                    image.root_names()?;
                    image.read(b"link", 1 << 20)
                });
                *if result.is_ok() { &mut read } else { &mut refused } += 1;
            };
            for cut in (0..good.len()).step_by(41) {
                try_one(good.get(..cut).unwrap());
            }
            let mut bytes = good.clone();
            for at in 0..good.len() {
                *bytes.get_mut(at).unwrap() ^= 0x5a;
                try_one(&bytes);
                *bytes.get_mut(at).unwrap() ^= 0x5a;
            }
            // Both happen often, or this tried nothing.
            assert!(read > 100 && refused > 100, "{compression}: {read} read, {refused} refused");
        }
    }

    #[test]
    fn what_is_not_an_image_is_refused() {
        let folder = Folder::new("superblock");
        folder.file("file", b"x");
        let good = folder.image("gzip", &[]);
        let refused = |at: usize, value: u8, why: &'static str| {
            let mut bytes = good.clone();
            *bytes.get_mut(at).unwrap() = value;
            assert_eq!(open(&bytes).err(), Some(Error::Bad(why)), "byte {at}");
        };
        refused(0, b'x', "no squashfs magic");
        refused(28, 3, "not version 4");
        refused(22, 40, "a bad block size");
        refused(12, 1, "a bad block size");
        refused(20, 3, "unsupported compression"); // lzo
        refused(71, 1, "tables past its end");
        assert_eq!(open(&[]).err(), Some(Error::Bad("something past its end")));
        let past = Image::open(Bytes(&good), 10, 9).err();
        assert_eq!(past, Some(Error::Bad("it starts past the end of the file")));
    }
}
