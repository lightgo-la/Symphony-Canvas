# Changes to zbus 5.19.0

This is [zbus](https://github.com/z-galaxy/zbus) 5.19.0 (MIT, see `LICENSE`) as published on
crates.io, with one fix. Only the Linux version of Symphony Canvas uses it.

- A header field with a code that zbus does not know is ignored, as the D-Bus specification asks.
  Such a message ended the connection before
  ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)). zbus 6.9.0 has the fix
  ([#2251](https://github.com/z-galaxy/zbus/pull/2251)); there is none for 5.x, which the
  screen-reader support (`accesskit_unix`) needs. Changed: `src/message/field_code.rs` and
  `src/message/fields.rs`.
- Left out: the tests, the benches and the examples, with what only they need in `Cargo.toml`.

Remove this folder and `[patch.crates-io]` in the app's `Cargo.toml` once `accesskit_unix` takes
zbus 6.9.0 or later. `cargo audit` does not look up packages from a folder, so until then new
advisories on zbus have to be looked for by hand.
