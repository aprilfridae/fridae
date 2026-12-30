# Private desktop runtime

Build the local image from the repository root on a Linux Docker host.

```sh
docker build -t fridae-private-desktop:1 packaging/docker/desktop
```

The Rust driver uses the local Docker socket and requires an already built image. Only run this on a trusted, dedicated server. Docker daemon access is highly privileged. Keep the socket out of the desktop container. The runtime uses the system Docker CLI at /usr/bin/docker and ignores remote contexts.

Each handle creates one disposable 1280 × 800 Xvfb display with Openbox, Mousepad and XTerm. The container runs as an unprivileged user with a read-only root filesystem, temporary home and temporary work area. It has no host mounts, published ports or external network. Files in the desktop disappear when the session ends. Browser and account connections remain separate. The driver requests removal on close and the display has a two-hour lifetime in case the app exits unexpectedly.

Run the integration test from app-rs on the same Linux host.

```sh
cargo test --no-default-features --bin fridae desktop_two_private_editors -- --ignored
```

This test creates two temporary desktops, saves a fixed test message in one, checks isolation and closes them. It requires no sign-in or access to the user's display. Ordinary unit tests do not contact Docker.
