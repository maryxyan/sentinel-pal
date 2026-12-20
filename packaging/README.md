# SentinelPal packaging

## Ubuntu

Install the `.deb` package built with `cargo-deb`, then enable the user unit:

```sh
systemctl --user enable --now sentinel-pal.service
```

The desktop entry is installed at
`/usr/share/applications/sentinel-pal.desktop`.

The systemd unit at `packaging/linux/sentinel-pal.service` can be copied to:

```text
~/.config/systemd/user/sentinel-pal.service
```

## Windows

See `packaging/windows/README.md` for `cargo-wix` MSI instructions.
