# Patched dependencies

- `xattr-0.2.3`: crates.io's xattr 0.2.3 with `src/sys/mod.rs` changed so
  `ENOATTR` is `ENODATA` on Linux and Android. libc 0.2.190 removed
  `libc::ENOATTR` there, and gpui 0.2 can't move to xattr 1.x (it comes in
  through zed-async-tar). Drop the patch once gpui updates.
