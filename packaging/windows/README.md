# Windows packaging

Build the SentinelPal overlay in release mode, then run `cargo-wix` from the
workspace root:

```powershell
cargo install cargo-wix
cargo build --release -p sentinel-overlay-app
cargo wix
```

The generated MSI should install `target\release\sentinel-overlay-app.exe`.
The Windows overlay includes a tray-menu scaffold for Watch Now, Pause Privacy,
Switch API Profile, and Quit. Application actions still need to be connected
to the overlay event loop.
