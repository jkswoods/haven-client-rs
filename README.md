# Haven Native

A single-window Rust desktop client for Haven, built with egui. The renderer connects directly to the server’s HTTP and Socket.IO APIs.

This branch is a development preview. The older 0.0.1 release uses a web view. The native client is a new implementation and does not yet cover every feature.

Build with stable Rust, a C/C++ toolchain and CMake. On Linux install the ALSA, OpenSSL, Wayland, OpenGL and xkbcommon development packages. The native workflow lists all build dependencies.

    cargo test --locked
    cargo run --locked

Provide your own Haven origin when signing in. The client has no preset server, saves the last address locally and keeps the session token in memory.
